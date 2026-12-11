# Security

## Reporting

Open a private security advisory: <https://github.com/juncaifeng/suba/security/advisories/new>.
Please do not open a public issue for token leaks, SSRF, or recipe sandbox escapes.

## Design notes

- The API binds `127.0.0.1` by default and requires `Authorization: Bearer <token>`
  (`~/.suba/token`) for everything except `/health`. Do not expose it to the internet without
  a TLS reverse proxy and a separate token.
- Recipes are **data**, not code: they contain CSS selectors and JSON paths only. The market
  installer verifies a SHA-256 declared in the manifest before writing a recipe.
- Fetches are limited to 8 MB responses with a 30 s timeout. The fetcher follows redirects.
- There is no arbitrary script execution in this version. If scripted collectors are added,
  they must run in a separate process with memory, time and domain limits.
- The UI opens links through the OS default browser (`rundll32 url.dll,FileProtocolHandler`);
  it never renders remote HTML inside the app process.

## Data

`~/.suba` holds the SQLite database, installed recipes, market cache, token and `ui.log`.
Delete that directory to remove all local data.
