use std::fmt::{self, Display, Formatter};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::str::FromStr;

const IPV4_BITS: u8 = 32;
const IPV6_BITS: u8 = 128;
const PORT_RANGE_SEPARATOR: char = '-';
const PREFIX_SEPARATOR: char = '/';

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NetworkProblem {
    MissingPrefixLength(String),
    InvalidAddress(String),
    InvalidPrefixLength(String),
    PrefixTooLong { network: String, maximum: u8 },
    HostBitsSet(String),
}

impl Display for NetworkProblem {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingPrefixLength(text) => write!(formatter, "{text:?} has no /prefix length"),
            Self::InvalidAddress(text) => write!(formatter, "{text:?} is not an IP address"),
            Self::InvalidPrefixLength(text) => {
                write!(formatter, "{text:?} has an invalid prefix length")
            }
            Self::PrefixTooLong { network, maximum } => {
                write!(
                    formatter,
                    "{network:?} has a prefix longer than {maximum} bits"
                )
            }
            Self::HostBitsSet(text) => {
                write!(
                    formatter,
                    "{text:?} sets bits beyond its prefix, so it is not a network"
                )
            }
        }
    }
}

impl std::error::Error for NetworkProblem {}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(try_from = "String", into = "String")]
pub struct IpNetwork {
    address: IpAddr,
    prefix_length: u8,
}

impl IpNetwork {
    pub const ANY_IPV4: Self = Self {
        address: IpAddr::V4(Ipv4Addr::UNSPECIFIED),
        prefix_length: 0,
    };
    pub const ANY_IPV6: Self = Self {
        address: IpAddr::V6(Ipv6Addr::UNSPECIFIED),
        prefix_length: 0,
    };

    pub fn address(self) -> IpAddr {
        self.address
    }

    pub fn prefix_length(self) -> u8 {
        self.prefix_length
    }

    pub fn single(address: IpAddr) -> Self {
        let prefix_length = match address {
            IpAddr::V4(_) => IPV4_BITS,
            IpAddr::V6(_) => IPV6_BITS,
        };
        Self {
            address,
            prefix_length,
        }
    }
}

fn host_bits_are_clear(address: IpAddr, prefix_length: u8) -> bool {
    match address {
        IpAddr::V4(address) => {
            let host_bits = u32::MAX.checked_shr(u32::from(prefix_length)).unwrap_or(0);
            u32::from(address) & host_bits == 0
        }
        IpAddr::V6(address) => {
            let host_bits = u128::MAX.checked_shr(u32::from(prefix_length)).unwrap_or(0);
            u128::from(address) & host_bits == 0
        }
    }
}

impl FromStr for IpNetwork {
    type Err = NetworkProblem;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let (address_text, prefix_text) = text
            .split_once(PREFIX_SEPARATOR)
            .ok_or_else(|| NetworkProblem::MissingPrefixLength(text.to_owned()))?;
        let address: IpAddr = address_text
            .parse()
            .map_err(|_unparsable| NetworkProblem::InvalidAddress(text.to_owned()))?;
        let prefix_length: u8 = prefix_text
            .parse()
            .map_err(|_unparsable| NetworkProblem::InvalidPrefixLength(text.to_owned()))?;
        let maximum = match address {
            IpAddr::V4(_) => IPV4_BITS,
            IpAddr::V6(_) => IPV6_BITS,
        };
        if prefix_length > maximum {
            return Err(NetworkProblem::PrefixTooLong {
                network: text.to_owned(),
                maximum,
            });
        }
        if !host_bits_are_clear(address, prefix_length) {
            return Err(NetworkProblem::HostBitsSet(text.to_owned()));
        }
        Ok(Self {
            address,
            prefix_length,
        })
    }
}

impl TryFrom<String> for IpNetwork {
    type Error = NetworkProblem;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        text.parse()
    }
}

impl From<IpNetwork> for String {
    fn from(network: IpNetwork) -> Self {
        network.to_string()
    }
}

impl Display for IpNetwork {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "{}{PREFIX_SEPARATOR}{}",
            self.address, self.prefix_length
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PortProblem {
    NotANumber(String),
    Zero(String),
    Reversed(String),
}

impl Display for PortProblem {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotANumber(text) => write!(formatter, "{text:?} is not a port or port range"),
            Self::Zero(text) => write!(formatter, "{text:?} uses port 0, which no rule can name"),
            Self::Reversed(text) => write!(formatter, "{text:?} ends before it starts"),
        }
    }
}

impl std::error::Error for PortProblem {}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(try_from = "String", into = "String")]
pub struct PortRange {
    first: u16,
    last: u16,
}

impl PortRange {
    pub fn new(first: u16, last: u16) -> Result<Self, PortProblem> {
        format!("{first}{PORT_RANGE_SEPARATOR}{last}").parse()
    }

    pub fn single(port: u16) -> Result<Self, PortProblem> {
        port.to_string().parse()
    }

    pub fn first(self) -> u16 {
        self.first
    }

    pub fn last(self) -> u16 {
        self.last
    }
}

impl FromStr for PortRange {
    type Err = PortProblem;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let not_a_number = || PortProblem::NotANumber(text.to_owned());
        let (first_text, last_text) = text
            .split_once(PORT_RANGE_SEPARATOR)
            .unwrap_or((text, text));
        let first: u16 = first_text.parse().map_err(|_unparsable| not_a_number())?;
        let last: u16 = last_text.parse().map_err(|_unparsable| not_a_number())?;
        if first == 0 {
            return Err(PortProblem::Zero(text.to_owned()));
        }
        if last < first {
            return Err(PortProblem::Reversed(text.to_owned()));
        }
        Ok(Self { first, last })
    }
}

impl TryFrom<String> for PortRange {
    type Error = PortProblem;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        text.parse()
    }
}

impl From<PortRange> for String {
    fn from(range: PortRange) -> Self {
        range.to_string()
    }
}

impl Display for PortRange {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        if self.first == self.last {
            return write!(formatter, "{}", self.first);
        }
        write!(
            formatter,
            "{}{PORT_RANGE_SEPARATOR}{}",
            self.first, self.last
        )
    }
}

#[cfg(test)]
mod tests {
    use std::net::{Ipv4Addr, Ipv6Addr};

    use proptest::prelude::*;

    use super::{IpNetwork, NetworkProblem, PortProblem, PortRange};

    #[test]
    fn parses_the_networks_hetzner_uses() {
        for text in [
            "0.0.0.0/0",
            "::/0",
            "203.0.113.7/32",
            "2a01:4f8::/32",
            "10.0.0.0/24",
        ] {
            let network: IpNetwork = text.parse().unwrap();
            assert_eq!(network.to_string(), text);
        }
    }

    #[test]
    fn refuses_what_is_not_a_network() {
        assert_eq!(
            "203.0.113.7".parse::<IpNetwork>(),
            Err(NetworkProblem::MissingPrefixLength(
                "203.0.113.7".to_owned()
            ))
        );
        assert!(matches!(
            "203.0.113.7/33".parse::<IpNetwork>(),
            Err(NetworkProblem::PrefixTooLong { .. })
        ));
        assert_eq!(
            "203.0.113.7/24".parse::<IpNetwork>(),
            Err(NetworkProblem::HostBitsSet("203.0.113.7/24".to_owned()))
        );
        assert!(matches!(
            "home/32".parse::<IpNetwork>(),
            Err(NetworkProblem::InvalidAddress(_))
        ));
    }

    #[test]
    fn parses_ports_and_ranges() {
        assert_eq!("22".parse::<PortRange>().unwrap().to_string(), "22");
        assert_eq!(
            "10000-20000".parse::<PortRange>().unwrap().to_string(),
            "10000-20000"
        );
        assert_eq!(
            "0".parse::<PortRange>(),
            Err(PortProblem::Zero("0".to_owned()))
        );
        assert_eq!(
            "443-80".parse::<PortRange>(),
            Err(PortProblem::Reversed("443-80".to_owned()))
        );
        assert!(matches!(
            "any".parse::<PortRange>(),
            Err(PortProblem::NotANumber(_))
        ));
    }

    proptest! {
        #[test]
        fn a_network_survives_printing_and_parsing(address in any::<u32>(), prefix_length in 0_u8..=32) {
            let host_bits = u32::MAX.checked_shr(u32::from(prefix_length)).unwrap_or(0);
            let network_address = Ipv4Addr::from(address & !host_bits);
            let text = format!("{network_address}/{prefix_length}");
            let network: IpNetwork = text.parse().unwrap();
            prop_assert_eq!(network.to_string(), text);
        }

        #[test]
        fn a_single_address_is_always_a_valid_network(address in any::<u128>()) {
            let network = IpNetwork::single(Ipv6Addr::from(address).into());
            prop_assert_eq!(network.to_string().parse::<IpNetwork>(), Ok(network));
        }

        #[test]
        fn a_port_range_survives_printing_and_parsing(first in 1_u16.., width in 0_u16..1000) {
            let last = first.saturating_add(width);
            let range = PortRange::new(first, last).unwrap();
            prop_assert_eq!(range.to_string().parse::<PortRange>(), Ok(range));
            prop_assert!(range.first() <= range.last());
        }
    }
}
