use std::sync::Arc;

use reqwest::{RequestBuilder, Response, Url};
use secrecy::{ExposeSecret, SecretString};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use tracing::{Level, event};

use crate::error::{Error, ErrorKind};
use crate::product::{
    BatchOutcome, Product, ProductId, ProductPage, ProductUpdate, ProductUpdateFailure,
};

const API_PATH: &str = "wp-json/wc/v3/";
const PRODUCTS_PATH: &str = "products";
const PRODUCTS_BATCH_PATH: &str = "products/batch";
const TOTAL_PAGES_HEADER: &str = "x-wp-totalpages";
const MAXIMUM_PAGE_SIZE: &str = "100";
const MAXIMUM_BATCH_SIZE: usize = 100;
const PRODUCT_FIELDS: &str = "id,name,sku,type,status,manage_stock,stock_quantity,stock_status,price,regular_price,sale_price,meta_data";

#[derive(Debug, Clone)]
pub struct Credentials {
    consumer_key: SecretString,
    consumer_secret: SecretString,
}

impl Credentials {
    pub fn new(consumer_key: impl Into<String>, consumer_secret: impl Into<String>) -> Self {
        Self {
            consumer_key: SecretString::from(consumer_key.into()),
            consumer_secret: SecretString::from(consumer_secret.into()),
        }
    }
}

#[derive(Debug, Clone)]
pub struct WooCommerce {
    inner: Arc<Inner>,
}

#[derive(Debug)]
struct Inner {
    http: reqwest::Client,
    api_url: Url,
    credentials: Credentials,
}

#[derive(Deserialize)]
struct ErrorBody {
    code: Option<String>,
    message: Option<String>,
}

#[derive(Deserialize)]
struct BatchResponse {
    #[serde(default)]
    update: Vec<BatchItem>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum BatchItem {
    Failed {
        id: ProductId,
        error: BatchItemError,
    },
    Updated(Box<Product>),
}

#[derive(Deserialize)]
struct BatchItemError {
    code: String,
    message: String,
}

#[derive(serde::Serialize)]
struct BatchRequest<'a> {
    update: &'a [ProductUpdate],
}

impl WooCommerce {
    pub fn new(store_url: &str, credentials: Credentials) -> Result<Self, Error> {
        let invalid = |reason: &dyn std::fmt::Display| {
            Error::new(ErrorKind::InvalidStoreUrl {
                url: store_url.to_owned(),
                reason: reason.to_string(),
            })
        };
        let store_root = Url::parse(&format!("{}/", store_url.trim_end_matches('/')))
            .map_err(|error| invalid(&error))?;
        if store_root.cannot_be_a_base() {
            return Err(invalid(&"it has no path"));
        }
        let api_url = store_root.join(API_PATH).map_err(|error| invalid(&error))?;
        Ok(Self {
            inner: Arc::new(Inner {
                http: reqwest::Client::new(),
                api_url,
                credentials,
            }),
        })
    }

    pub async fn products_page(&self, page_number: u32) -> Result<ProductPage, Error> {
        let page_number_text = page_number.to_string();
        let request = self.get(PRODUCTS_PATH)?.query(&[
            ("per_page", MAXIMUM_PAGE_SIZE),
            ("page", page_number_text.as_str()),
            ("orderby", "id"),
            ("order", "asc"),
            ("_fields", PRODUCT_FIELDS),
        ]);
        let response = send(request).await?;
        let total_pages = total_pages(&response)?;
        let products = decode(response).await?;
        event!(
            name: "woocommerce.products.page",
            Level::DEBUG,
            page.number = page_number,
            page.total = total_pages,
            "read WooCommerce product page {{page.number}} of {{page.total}}",
        );
        Ok(ProductPage {
            products,
            total_pages,
        })
    }

    pub async fn products(&self) -> Result<Vec<Product>, Error> {
        let mut products = Vec::new();
        let mut page_number: u32 = 1;
        loop {
            let page = self.products_page(page_number).await?;
            products.extend(page.products);
            if page_number >= page.total_pages {
                return Ok(products);
            }
            page_number = page_number.saturating_add(1);
        }
    }

    pub async fn update_products(&self, updates: &[ProductUpdate]) -> Result<BatchOutcome, Error> {
        let mut outcome = BatchOutcome::default();
        for chunk in updates.chunks(MAXIMUM_BATCH_SIZE) {
            let request = self
                .post(PRODUCTS_BATCH_PATH)?
                .json(&BatchRequest { update: chunk });
            let response: BatchResponse = decode(send(request).await?).await?;
            for item in response.update {
                match item {
                    BatchItem::Updated(product) => outcome.updated.push(*product),
                    BatchItem::Failed { id, error } => outcome.failed.push(ProductUpdateFailure {
                        id,
                        code: error.code,
                        message: error.message,
                    }),
                }
            }
        }
        event!(
            name: "woocommerce.products.update",
            Level::DEBUG,
            products.updated = outcome.updated.len(),
            products.failed = outcome.failed.len(),
            "updated {{products.updated}} WooCommerce products, {{products.failed}} failed",
        );
        Ok(outcome)
    }

    fn url(&self, path: &str) -> Result<Url, Error> {
        self.inner.api_url.join(path).map_err(|error| {
            Error::new(ErrorKind::InvalidStoreUrl {
                url: self.inner.api_url.to_string(),
                reason: error.to_string(),
            })
        })
    }

    fn authenticated(&self, request: RequestBuilder) -> RequestBuilder {
        let credentials = &self.inner.credentials;
        request.basic_auth(
            credentials.consumer_key.expose_secret(),
            Some(credentials.consumer_secret.expose_secret()),
        )
    }

    fn get(&self, path: &str) -> Result<RequestBuilder, Error> {
        Ok(self.authenticated(self.inner.http.get(self.url(path)?)))
    }

    fn post(&self, path: &str) -> Result<RequestBuilder, Error> {
        Ok(self.authenticated(self.inner.http.post(self.url(path)?)))
    }
}

async fn send(request: RequestBuilder) -> Result<Response, Error> {
    let response = request.send().await?;
    let status = response.status();
    if status.is_success() {
        return Ok(response);
    }
    let body = response.bytes().await?;
    let parsed = serde_json::from_slice::<ErrorBody>(&body).ok();
    let code = parsed.as_ref().and_then(|error| error.code.clone());
    let message = parsed
        .and_then(|error| error.message)
        .unwrap_or_else(|| String::from_utf8_lossy(&body).into_owned());
    Err(Error::new(ErrorKind::Status {
        status: status.as_u16(),
        code,
        message,
    }))
}

async fn decode<T: DeserializeOwned>(response: Response) -> Result<T, Error> {
    let body = response.bytes().await?;
    Ok(serde_json::from_slice(&body)?)
}

fn total_pages(response: &Response) -> Result<u32, Error> {
    let Some(header) = response.headers().get(TOTAL_PAGES_HEADER) else {
        return Ok(1);
    };
    let text = String::from_utf8_lossy(header.as_bytes());
    text.trim()
        .parse()
        .map_err(|error: std::num::ParseIntError| {
            Error::new(ErrorKind::InvalidTotalPages {
                value: text.to_string(),
                reason: error.to_string(),
            })
        })
}
