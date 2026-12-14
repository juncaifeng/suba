//! Full-text extraction for feeds that only publish an excerpt.
//!
//! Fetches the linked article and keeps the readable body (paragraphs, headings, quotes and
//! a few images) as simple HTML. No scripting, no per-site code: container hints first, then
//! the densest readable block. The result is cached back into the item.

use anyhow::{anyhow, Context, Result};
use scraper::{Html, Selector};

/// Upper bound for an article page; anything larger is almost certainly not an article.
const MAX_PAGE_BYTES: u64 = 5 * 1024 * 1024;
/// Images kept from one article.
const MAX_IMAGES: usize = 6;
/// A result shorter than this is treated as an extraction failure.
const MIN_TEXT_CHARS: usize = 400;

pub struct Extracted {
    pub html: String,
    pub text_chars: usize,
}

/// Some sites (WeChat above all) serve a verification page to bare bots. Article pages are
/// fetched with a browser-compatible UA that still names suba, plus a normal language header.
const ARTICLE_USER_AGENT: &str = concat!(
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) ",
    "Chrome/131.0.0.0 Safari/537.36 suba/",
    env!("CARGO_PKG_VERSION")
);

pub async fn fetch(client: &reqwest::Client, url: &str) -> Result<String> {
    let resp = client
        .get(url)
        .header(reqwest::header::ACCEPT, "text/html,application/xhtml+xml")
        .header(reqwest::header::USER_AGENT, ARTICLE_USER_AGENT)
        .header(reqwest::header::ACCEPT_LANGUAGE, "zh-CN,zh;q=0.9,en;q=0.8")
        .send()
        .await
        .with_context(|| format!("GET {url}"))?
        .error_for_status()
        .with_context(|| format!("GET {url}"))?;
    if resp
        .content_length()
        .is_some_and(|len| len > MAX_PAGE_BYTES)
    {
        return Err(anyhow!("原文页面超过 {} MB", MAX_PAGE_BYTES / 1024 / 1024));
    }
    let bytes = resp.bytes().await.with_context(|| format!("read {url}"))?;
    if bytes.len() as u64 > MAX_PAGE_BYTES {
        return Err(anyhow!("原文页面超过 {} MB", MAX_PAGE_BYTES / 1024 / 1024));
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// Extracts the article body. `page_url` resolves relative links and images.
pub fn extract(page_html: &str, page_url: &str) -> Option<Extracted> {
    let doc = Html::parse_document(page_html);
    let container = choose_container(&doc)?;

    let block_sel = Selector::parse("h1, h2, h3, h4, p, blockquote, li, img").ok()?;
    let mut blocks: Vec<String> = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut text_chars = 0usize;
    let mut images = 0usize;

    for node in container.select(&block_sel) {
        if inside_noise(&node) {
            continue;
        }
        let tag = node.value().name();
        if tag == "img" {
            if images >= MAX_IMAGES || is_icon(&node) {
                continue;
            }
            let Some(src) = image_src(&node) else {
                continue;
            };
            let abs = crate::util::absolutize(page_url, &src);
            if !(abs.starts_with("http://") || abs.starts_with("https://")) {
                continue;
            }
            blocks.push(format!("<img src=\"{}\">", escape_attr(&abs)));
            images += 1;
            continue;
        }

        let text = collapse(&node.text().collect::<Vec<_>>().join(" "));
        if text.is_empty() {
            continue;
        }
        let min = if matches!(tag, "h1" | "h2" | "h3" | "h4") {
            4
        } else {
            25
        };
        if text.chars().count() < min {
            continue;
        }
        // Nested <li><p> / <blockquote><p> would otherwise be emitted twice.
        let normalized = text.trim_start_matches("· ").to_ascii_lowercase();
        if !seen.insert(normalized) {
            continue;
        }
        text_chars += text.chars().count();
        let block = match tag {
            "h1" | "h2" | "h3" | "h4" => format!("<h2>{}</h2>", escape_text(&text)),
            "li" => format!("<p>· {}</p>", escape_text(&text)),
            "blockquote" => format!("<blockquote>{}</blockquote>", escape_text(&text)),
            _ => format!("<p>{}</p>", escape_text(&text)),
        };
        if blocks.last() != Some(&block) {
            blocks.push(block);
        }
    }

    if text_chars < MIN_TEXT_CHARS || blocks.len() < 2 {
        return None;
    }
    Some(Extracted {
        html: blocks.join("\n"),
        text_chars,
    })
}

fn choose_container(doc: &Html) -> Option<scraper::ElementRef<'_>> {
    // Article-level hints first; the first selector with a readable amount of text wins.
    const HINTS: &[&str] = &[
        "article",
        "#js_content",
        "[class*=\"rich_media_content\"]",
        "[class*=\"dropcap\"]",
        "[class*=\"prose\"]",
        "[class*=\"article-body\"]",
        "[class*=\"articleBody\"]",
        "[class*=\"post-content\"]",
        "[class*=\"entry-content\"]",
        "[class*=\"markdown-body\"]",
        "[role=main]",
        "main",
    ];
    let p_sel = Selector::parse("p").ok()?;
    let mut fallback: Option<(usize, scraper::ElementRef<'_>)> = None;
    for hint in HINTS {
        let Ok(sel) = Selector::parse(hint) else {
            continue;
        };
        for el in doc.select(&sel) {
            let score: usize = el
                .select(&p_sel)
                .map(|p| p.text().collect::<String>().chars().count())
                .sum();
            if score >= MIN_TEXT_CHARS {
                return Some(el);
            }
            if fallback.is_none() || score > fallback.map_or(0, |(s, _)| s) {
                fallback = Some((score, el));
            }
        }
    }
    fallback.and_then(|(score, el)| (score >= MIN_TEXT_CHARS).then_some(el))
}

fn inside_noise(node: &scraper::ElementRef<'_>) -> bool {
    let mut current = node.parent();
    while let Some(parent) = current {
        if let Some(el) = scraper::ElementRef::wrap(parent) {
            if matches!(
                el.value().name(),
                "nav" | "header" | "footer" | "aside" | "form" | "script" | "style" | "noscript"
            ) {
                return true;
            }
        }
        current = parent.parent();
    }
    false
}

fn image_src(node: &scraper::ElementRef<'_>) -> Option<String> {
    let value = node.value();
    let src = value.attr("src").or_else(|| value.attr("data-src"))?;
    let src = src.trim();
    if src.is_empty()
        || src.starts_with("data:")
        || src.starts_with("javascript:")
        || src.starts_with("file:")
    {
        return None;
    }
    Some(src.to_string())
}

fn is_icon(node: &scraper::ElementRef<'_>) -> bool {
    let value = node.value();
    for attr in ["width", "height"] {
        if let Some(raw) = value.attr(attr) {
            if raw.trim().parse::<u32>().is_ok_and(|n| n <= 64) {
                return true;
            }
        }
    }
    let class = value.attr("class").unwrap_or("").to_ascii_lowercase();
    let alt = value.attr("alt").unwrap_or("").to_ascii_lowercase();
    class.contains("avatar")
        || class.contains("icon")
        || class.contains("logo")
        || class.contains("sprite")
        || alt.contains("avatar")
        || alt.contains("logo")
}

fn collapse(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn escape_text(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn escape_attr(text: &str) -> String {
    escape_text(text).replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = r#"
        <html><body>
        <nav><p>Home Products Pricing Sign in</p></nav>
        <article>
          <h1>DeepSeek V4 preview</h1>
          <p>The first paragraph of the article explains what changed and why it matters for
             developers building on the model.</p>
          <img src="/static/hero.png" width="800" height="450">
          <p>Second paragraph carries enough text to be kept by the extractor; this is the body
             readers actually want when the feed only ships a teaser instead of the full text of
             the essay they clicked on.</p>
          <p>Third paragraph adds a little more substance so the container threshold is met even
             when only paragraph text is counted, not headings or quotes.</p>
          <blockquote>An important pull quote from the article.</blockquote>
          <img src="data:image/png;base64,AAAA">
        </article>
        <footer><p>Copyright and other boilerplate that must not appear.</p></footer>
        </body></html>
    "#;

    #[test]
    fn extracts_article_body_without_navigation_or_footer() {
        let out = extract(PAGE, "https://www.deepseek.com/news/v4-preview/").expect("body");
        assert!(out.html.contains("<h2>DeepSeek V4 preview</h2>"));
        assert!(out.html.contains("first paragraph"));
        assert!(out.html.contains("Second paragraph"));
        assert!(out.html.contains("<blockquote>"));
        assert!(out.html.contains("https://www.deepseek.com/static/hero.png"));
        assert!(!out.html.contains("Home Products"));
        assert!(!out.html.contains("boilerplate"));
        assert!(out.text_chars >= MIN_TEXT_CHARS);
    }

    #[test]
    fn refuses_pages_without_an_article() {
        assert!(extract("<html><body><p>short</p></body></html>", "https://e.com").is_none());
    }
}
