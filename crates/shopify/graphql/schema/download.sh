#!/usr/bin/env bash
set -euo pipefail

version="${1:?usage: download.sh <admin api version, such as 2026-10>}"
directory="$(cd "$(dirname "$0")" && pwd)"

nix run nixpkgs#jq -- -n --rawfile query "$directory/introspection.graphql" '{query: $query}' |
  curl --fail --silent --show-error \
    --header 'Content-Type: application/json' \
    --data @- \
    "https://shopify.dev/admin-graphql-direct-proxy/$version" |
  nix run nixpkgs#jq -- -c '{data: {__schema: (.data.__schema | .types |= map(
      del(.description,
          (.fields[]? | .description),
          (.fields[]?.args[]? | .description),
          (.inputFields[]? | .description),
          (.enumValues[]? | .description))))}}' \
    >"$directory/admin-$version.json"
