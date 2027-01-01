//! Fetching addresses that people gave.
//!
//! A server manager may link any public page, but never something inside the
//! network the bot runs in: every address is checked after it was resolved,
//! and the connection goes to exactly what was checked.

use std::net::{IpAddr, Ipv6Addr, SocketAddr};
use std::time::Duration;

use reqwest::Url;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("only public https:// addresses can be used")]
    NotPublic,
    #[error("the page cannot be reached")]
    Unreachable,
    #[error("the page answered {0}")]
    Status(u16),
    #[error("the page is too large")]
    TooLarge,
    #[error("the page is not text")]
    NotText,
}

const REDIRECTS: usize = 3;
const TIMEOUT: Duration = Duration::from_secs(15);

/// The text of a public page.
pub async fn page(address: &str, limit: usize) -> Result<String, Error> {
    crate::ensure_crypto_provider();
    let mut url = Url::parse(address).map_err(|_| Error::NotPublic)?;
    for _ in 0..=REDIRECTS {
        let (host, addresses) = resolve(&url).await?;
        let web = reqwest::Client::builder()
            .user_agent(concat!(
                "HimekoBot/",
                env!("CARGO_PKG_VERSION"),
                " (+",
                env!("CARGO_PKG_REPOSITORY"),
                ")"
            ))
            .resolve_to_addrs(&host, &addresses)
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .timeout(TIMEOUT)
            .build()
            .map_err(|_| Error::Unreachable)?;
        let mut answer = web
            .get(url.clone())
            .send()
            .await
            .map_err(|_| Error::Unreachable)?;
        if answer.status().is_redirection() {
            let next = answer
                .headers()
                .get("location")
                .and_then(|next| next.to_str().ok())
                .ok_or(Error::Unreachable)?;
            url = url.join(next).map_err(|_| Error::NotPublic)?;
            continue;
        }
        if !answer.status().is_success() {
            return Err(Error::Status(answer.status().as_u16()));
        }
        let kind = answer
            .headers()
            .get("content-type")
            .and_then(|kind| kind.to_str().ok())
            .unwrap_or_default()
            .to_ascii_lowercase();
        if !(kind.starts_with("text/") || kind.starts_with("application/json")) {
            return Err(Error::NotText);
        }
        let body = body(&mut answer, limit).await?;
        let text = String::from_utf8_lossy(&body);
        return Ok(if kind.starts_with("text/html") {
            visible(&text)
        } else {
            text.into_owned()
        });
    }
    Err(Error::Unreachable)
}

/// Reads no more than allowed, whatever the other side announces.
pub async fn body(answer: &mut reqwest::Response, limit: usize) -> Result<Vec<u8>, Error> {
    let mut body = Vec::new();
    while let Some(chunk) = answer.chunk().await.map_err(|_| Error::Unreachable)? {
        body.extend_from_slice(&chunk);
        if body.len() > limit {
            return Err(Error::TooLarge);
        }
    }
    Ok(body)
}

/// A file somebody attached. Only Discord's own hosts are asked.
pub async fn attachment(
    web: &reqwest::Client,
    address: &str,
    limit: usize,
) -> Result<Vec<u8>, Error> {
    let url = Url::parse(address).map_err(|_| Error::NotPublic)?;
    if url.scheme() != "https"
        || !matches!(
            url.host_str(),
            Some(
                "cdn.discordapp.com"
                    | "media.discordapp.net"
                    | "images-ext-1.discordapp.net"
                    | "images-ext-2.discordapp.net"
            )
        )
    {
        return Err(Error::NotPublic);
    }
    let mut answer = web.get(url).send().await.map_err(|_| Error::Unreachable)?;
    if !answer.status().is_success() {
        return Err(Error::Status(answer.status().as_u16()));
    }
    body(&mut answer, limit).await
}

async fn resolve(url: &Url) -> Result<(String, Vec<SocketAddr>), Error> {
    let host = url.host_str().ok_or(Error::NotPublic)?.to_owned();
    if url.scheme() != "https"
        || url.port().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err(Error::NotPublic);
    }
    let bare = host.trim_matches(['[', ']']);
    let addresses: Vec<SocketAddr> = tokio::net::lookup_host((bare, 443))
        .await
        .map_err(|_| Error::Unreachable)?
        .collect();
    if addresses.is_empty() {
        return Err(Error::Unreachable);
    }
    if !addresses.iter().all(|address| is_public(address.ip())) {
        return Err(Error::NotPublic);
    }
    Ok((host, addresses))
}

fn is_public(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(address) => {
            let [a, b, c, _] = address.octets();
            !(address.is_private()
                || address.is_loopback()
                || address.is_link_local()
                || address.is_broadcast()
                || address.is_documentation()
                || address.is_multicast()
                || a == 0
                || a >= 240
                || (a == 100 && (64..128).contains(&b))
                || (a == 192 && b == 0 && c == 0)
                || (a == 198 && (b == 18 || b == 19)))
        }
        IpAddr::V6(address) => {
            if let Some(inner) = embedded(address) {
                return is_public(IpAddr::V4(inner));
            }
            // Only global unicast, without the documentation and tunnel ranges.
            let [a, b, ..] = address.segments();
            (0x2000..0x4000).contains(&a)
                && !(a == 0x2001 && (b == 0x0db8 || b < 0x0200))
                && a != 0x2002
        }
    }
}

/// An IPv4 address written as an IPv6 one.
fn embedded(address: Ipv6Addr) -> Option<std::net::Ipv4Addr> {
    address.to_ipv4_mapped().or_else(|| {
        let [a, b, c, d, e, f, high, low] = address.segments();
        ([a, b, c, d, e, f] == [0x64, 0xff9b, 0, 0, 0, 0]).then(|| {
            let ([a, b], [c, d]) = (high.to_be_bytes(), low.to_be_bytes());
            std::net::Ipv4Addr::new(a, b, c, d)
        })
    })
}

/// What a reader of the page sees, roughly.
pub fn visible(html: &str) -> String {
    let mut out = String::new();
    let mut rest = html;
    // Made once, or a page full of tags would take minutes.
    let lower = html.to_ascii_lowercase();
    let mut comments = true;
    while let Some(start) = rest.find('<') {
        out.push_str(&rest[..start]);
        let tag = &rest[start..];
        let name: String = tag[1..]
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '/' || *c == '!')
            .collect::<String>()
            .to_ascii_lowercase();
        let hidden = ["script", "style", "noscript", "svg", "head", "template"]
            .into_iter()
            .find(|hidden| *hidden == name);
        let end = match hidden {
            // Everything up to the end of the element.
            Some(hidden) => find_end(&lower[html.len() - tag.len()..], hidden),
            None if comments && tag.starts_with("<!--") => {
                let end = tag.find("-->").map(|at| at + 3);
                comments = end.is_some();
                end.or_else(|| tag.find('>').map(|at| at + 1))
            }
            None => tag.find('>').map(|at| at + 1),
        };
        let block = [
            "p", "/p", "br", "br/", "li", "/li", "div", "/div", "tr", "/tr", "h1", "/h1", "h2",
            "/h2", "h3", "/h3", "h4", "/h4",
        ];
        out.push_str(if block.contains(&name.as_str()) {
            "\n"
        } else {
            " "
        });
        rest = end.map_or("", |end| &tag[end..]);
    }
    out.push_str(rest);
    let text = entities(&out);
    let mut lines: Vec<String> = text
        .lines()
        .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
        .collect();
    lines.dedup_by(|a, b| a.is_empty() && b.is_empty());
    lines.join("\n").trim().to_owned()
}

/// `tag` is in lower case.
fn find_end(tag: &str, name: &str) -> Option<usize> {
    let close = format!("</{name}");
    let at = tag.find(&close)?;
    tag[at..].find('>').map(|end| at + end + 1)
}

pub fn entities(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let end = rest
            .char_indices()
            .take(12)
            .find(|(_, c)| *c == ';')
            .map(|(end, _)| end);
        let found = end.and_then(|end| {
            let name = &rest[1..end];
            let c = match name {
                "amp" => '&',
                "lt" => '<',
                "gt" => '>',
                "quot" => '"',
                "apos" => '\'',
                "nbsp" => ' ',
                "ndash" => '–',
                "mdash" => '—',
                "hellip" => '…',
                "rsquo" => '’',
                "lsquo" => '‘',
                "rdquo" => '”',
                "ldquo" => '“',
                _ => {
                    let number = name.strip_prefix('#')?;
                    let code = match number.strip_prefix(['x', 'X']) {
                        Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                        None => number.parse().ok()?,
                    };
                    char::from_u32(code)?
                }
            };
            Some((c, end))
        });
        match found {
            Some((c, end)) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inner_addresses_are_recognized() {
        for inner in [
            "127.0.0.1",
            "10.1.2.3",
            "172.16.0.1",
            "192.168.1.1",
            "169.254.169.254",
            "100.64.0.1",
            "0.0.0.0",
            "198.18.0.1",
            "224.0.0.1",
            "255.255.255.255",
            "::1",
            "::",
            "fe80::1",
            "fc00::1",
            "fd12::1",
            "ff02::1",
            "::ffff:127.0.0.1",
            "::ffff:10.0.0.1",
            "64:ff9b::a00:1",
            "2001:db8::1",
            "2002:7f00:1::",
        ] {
            assert!(!is_public(inner.parse().unwrap()), "{inner}");
        }
        for public in [
            "1.1.1.1",
            "8.8.8.8",
            "2606:4700:4700::1111",
            "172.32.0.1",
            "::ffff:1.1.1.1",
        ] {
            assert!(is_public(public.parse().unwrap()), "{public}");
        }
    }

    #[tokio::test]
    async fn only_public_https_pages_are_asked() {
        for address in [
            "http://example.com",
            "https://127.0.0.1/",
            "https://[::1]/",
            "https://localhost/",
            "https://user:pw@example.com/",
            "https://example.com:8443/",
            "file:///etc/passwd",
            "https://0x7f000001/",
            "x",
        ] {
            assert!(
                matches!(
                    page(address, 10).await,
                    Err(Error::NotPublic | Error::Unreachable)
                ),
                "{address}"
            );
        }
        let web = reqwest::Client::new();
        assert!(matches!(
            attachment(&web, "https://cdn.discordapp.com.evil.example/a", 9).await,
            Err(Error::NotPublic)
        ));
    }

    #[test]
    fn pages_become_text() {
        let html = "<html><head><title>x</title></head><body><script>if (a < b) { evil() }</script><h1>Nội&nbsp;quy</h1><p>Một &amp; hai</p><!-- <p>ẩn</p> --><li>A &lt;b&gt; &#7889; R&D</li>";
        assert_eq!(visible(html), "Nội quy\n\nMột & hai\n\nA <b> ố R&D");
        assert_eq!(visible("không có thẻ <"), "không có thẻ");
        assert_eq!(visible("<script>dang dở"), "");
    }

    #[test]
    fn hostile_pages_are_read_in_time() {
        let started = std::time::Instant::now();
        for part in [
            "<!--a>",
            "<svg></svg>",
            "<!--",
            "<svg>",
            "<a",
            "<!--a-->",
            "<style></style",
        ] {
            visible(&part.repeat(1_000_000 / part.len()));
        }
        assert!(started.elapsed().as_secs() < 10, "{:?}", started.elapsed());
    }
}
