//! Where game news come from, and how each place writes them.
//!
//! Only public feeds and pages are read, without accounts or cookies. Nothing
//! is guessed: an answer that does not look as expected is an error.

use himeko_core::bulletin::{Category, Item, classify};
use jiff::Timestamp;
use quick_xml::Reader;
use quick_xml::events::Event;
use serde_json::Value;

use crate::call::shorten;
use crate::web::{entities, visible};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    HoyoLab,
    HoyoCodes,
    Steam,
    Riot,
    Rss,
    Fortnite,
    FreeFire,
    Endfield,
    Epic,
    Gog,
    MinecraftNews,
    MinecraftPatches,
}

#[derive(Debug, Clone, Copy)]
pub struct Source {
    pub name: &'static str,
    pub game: &'static str,
    pub url: &'static str,
    pub format: Format,
    /// Seconds between requests in the best and in the quietest case.
    pub fastest: i64,
    pub slowest: i64,
    /// Published by the game's own company.
    pub official: bool,
}

const fn source(
    name: &'static str,
    game: &'static str,
    format: Format,
    url: &'static str,
) -> Source {
    let (fastest, slowest) = match format {
        Format::HoyoLab | Format::Steam | Format::Rss | Format::Fortnite => (60, 600),
        Format::Riot | Format::FreeFire | Format::Endfield | Format::HoyoCodes => (120, 900),
        Format::MinecraftNews | Format::MinecraftPatches => (240, 1800),
        Format::Epic => (120, 1800),
        Format::Gog => (600, 3600),
    };
    Source {
        name,
        game,
        url,
        format,
        fastest,
        slowest,
        official: !matches!(format, Format::HoyoCodes),
    }
}

macro_rules! hoyolab {
    ($name:literal, $game:literal, $id:literal, $type:literal) => {
        source(
            $name,
            $game,
            Format::HoyoLab,
            concat!(
                "https://bbs-api-os.hoyolab.com/community/post/wapi/getNewsList?gids=",
                $id,
                "&type=",
                $type,
                "&page_size=10"
            ),
        )
    };
}
macro_rules! codes {
    ($name:literal, $game:literal, $id:literal) => {
        source(
            $name,
            $game,
            Format::HoyoCodes,
            concat!("https://hoyo-codes.seria.moe/codes?game=", $id),
        )
    };
}
macro_rules! steam {
    ($name:literal, $game:literal, $id:literal) => {
        source(
            $name,
            $game,
            Format::Steam,
            concat!(
                "https://api.steampowered.com/ISteamNews/GetNewsForApp/v2/?appid=",
                $id,
                "&count=10&maxlength=600&feeds=steam_community_announcements"
            ),
        )
    };
}

pub const SOURCES: &[Source] = &[
    codes!("genshin-codes", "genshin", "genshin"),
    codes!("hsr-codes", "hsr", "hkrpg"),
    codes!("zzz-codes", "zzz", "nap"),
    codes!("hi3-codes", "hi3", "honkai3rd"),
    codes!("tot-codes", "tot", "tot"),
    hoyolab!("genshin-news", "genshin", "2", "1"),
    hoyolab!("genshin-events", "genshin", "2", "2"),
    hoyolab!("hsr-news", "hsr", "6", "1"),
    hoyolab!("hsr-events", "hsr", "6", "2"),
    hoyolab!("zzz-news", "zzz", "8", "1"),
    hoyolab!("zzz-events", "zzz", "8", "2"),
    hoyolab!("hi3-news", "hi3", "1", "1"),
    hoyolab!("hi3-events", "hi3", "1", "2"),
    hoyolab!("tot-news", "tot", "4", "1"),
    hoyolab!("tot-events", "tot", "4", "2"),
    hoyolab!("petit-planet-news", "petit_planet", "10", "1"),
    hoyolab!("petit-planet-events", "petit_planet", "10", "2"),
    steam!("wuwa-steam", "wuwa", "3513350"),
    source(
        "lol-news",
        "lol",
        Format::Riot,
        "https://www.leagueoflegends.com/vi-vn/news/",
    ),
    source(
        "valorant-news",
        "valorant",
        Format::Riot,
        "https://playvalorant.com/vi-vn/news/",
    ),
    source(
        "tft-news",
        "tft",
        Format::Riot,
        "https://teamfighttactics.leagueoflegends.com/vi-vn/news/",
    ),
    source(
        "wild-rift-news",
        "wild_rift",
        Format::Riot,
        "https://wildrift.leagueoflegends.com/vi-vn/news/",
    ),
    source(
        "2xko-news",
        "2xko",
        Format::Riot,
        "https://2xko.riotgames.com/en-us/news/",
    ),
    source(
        "riftbound-news",
        "riftbound",
        Format::Riot,
        "https://riftbound.leagueoflegends.com/en-us/news/",
    ),
    source(
        "lien-quan-news",
        "lien_quan",
        Format::Rss,
        "https://lienquan.garena.vn/feed/",
    ),
    source(
        "free-fire-news",
        "free_fire",
        Format::FreeFire,
        "https://ff.garena.com/vn/news/",
    ),
    source(
        "fc-online-news",
        "fc_online",
        Format::Rss,
        "https://fconline.garena.vn/feed/",
    ),
    source(
        "endfield-news",
        "endfield",
        Format::Endfield,
        "https://endfield.gryphline.com/en-us/news",
    ),
    steam!("blue-archive-steam", "blue_archive", "3557620"),
    steam!("reverse-1999-steam", "reverse_1999", "3092660"),
    steam!("umamusume-steam", "umamusume", "3224770"),
    steam!("steam-client", "steam", "593110"),
    source(
        "epic-free",
        "epic",
        Format::Epic,
        "https://store-site-backend-static.ak.epicgames.com/freeGamesPromotions?locale=en-US&country=VN&allowCountries=VN",
    ),
    source(
        "gog-free",
        "gog",
        Format::Gog,
        "https://catalog.gog.com/v1/catalog?limit=20&price=between:0,0&discounted=eq:true&order=desc:trending",
    ),
    steam!("warframe-steam", "warframe", "230410"),
    source(
        "fortnite-status",
        "fortnite",
        Format::Fortnite,
        "https://status.epicgames.com/history.atom",
    ),
    steam!("overwatch-steam", "overwatch", "2357570"),
    source(
        "minecraft-news",
        "minecraft",
        Format::MinecraftNews,
        "https://launchercontent.mojang.com/v2/news.json",
    ),
    source(
        "minecraft-patches",
        "minecraft",
        Format::MinecraftPatches,
        "https://launchercontent.mojang.com/v2/javaPatchNotes.json",
    ),
];

/// Games of the catalog without a suitable source, and why.
pub const GAPS: &[(&str, &str, &str)] = &[
    (
        "pgr",
        "Trang chính thức không có nguồn tin đọc được",
        "The official site has no readable feed",
    ),
    (
        "lor",
        "Trang chính thức không còn mục tin tức",
        "The official site no longer has a news page",
    ),
    (
        "pubgm",
        "Danh sách tin chính thức dừng từ năm 2023",
        "The official list stopped in 2023",
    ),
    (
        "arknights",
        "Trang chính thức không có nguồn tin đọc được",
        "The official site has no readable feed",
    ),
    (
        "nikke",
        "Chưa kết nối được tới trang chính thức",
        "The official site could not be reached",
    ),
    (
        "twitch_drops",
        "Twitch không có API công khai cho danh sách Drops",
        "Twitch has no public API that lists Drops",
    ),
];

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Page {
    pub items: Vec<Item>,
    /// Times at which something is going to change.
    pub known: Vec<i64>,
    /// Everything that is valid now is on this page.
    pub complete: bool,
}

type Read<T> = Result<T, String>;

pub fn read(source: &Source, body: &str) -> Read<Page> {
    let json = || serde_json::from_str::<Value>(body).map_err(|error| format!("not JSON: {error}"));
    let items = match source.format {
        Format::HoyoLab => hoyolab(source, &json()?)?,
        Format::HoyoCodes => {
            let items = codes(source, &json()?)?;
            return Ok(Page {
                items,
                complete: true,
                ..Page::default()
            });
        }
        Format::Steam => steam(source, &json()?)?,
        Format::Riot => riot(source, body)?,
        Format::Rss => rss(source, body)?,
        Format::Fortnite => fortnite(source, body)?,
        Format::FreeFire => free_fire(source, body)?,
        Format::Endfield => endfield(source, body)?,
        Format::Epic => return epic(source, &json()?),
        Format::Gog => {
            let items = gog(source, &json()?)?;
            return Ok(Page {
                items,
                complete: true,
                ..Page::default()
            });
        }
        Format::MinecraftNews => minecraft_news(source, &json()?)?,
        Format::MinecraftPatches => minecraft_patches(source, &json()?)?,
    };
    if items.is_empty() {
        return Err("no entries were found".into());
    }
    let known = items
        .iter()
        .flat_map(|item| [item.starts, item.ends])
        .flatten()
        .collect();
    Ok(Page {
        items,
        known,
        complete: false,
    })
}

fn item(source: &Source, category: Category, identity: impl Into<String>, title: &str) -> Item {
    Item {
        game: source.game.into(),
        category,
        identity: identity.into(),
        title: shorten(&line(title), 250),
        summary: String::new(),
        url: None,
        image: None,
        source: source.name.into(),
        published: None,
        starts: None,
        ends: None,
    }
}

fn line(text: &str) -> String {
    entities(text)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn summary(html: &str) -> String {
    shorten(&line(&visible(html)), 400)
}

/// Only complete web addresses are shown.
fn link(address: &str) -> Option<String> {
    let url = reqwest::Url::parse(address.trim()).ok()?;
    (url.scheme() == "https" && url.has_host() && address.len() <= 500).then(|| url.into())
}

fn text<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value
        .get(key)?
        .as_str()
        .map(str::trim)
        .filter(|text| !text.is_empty())
}

fn seconds(value: &Value, key: &str) -> Option<i64> {
    let value = value.get(key)?;
    value
        .as_i64()
        .or_else(|| value.as_str()?.parse().ok())
        .filter(|at| *at > 0)
}

fn moment(text: &str) -> Option<i64> {
    text.parse::<Timestamp>().ok().map(Timestamp::as_second)
}

/// Dates without a time become midnight UTC, which marks them as inexact.
fn day(year: &str, month: &str, day: &str) -> Option<i64> {
    moment(&format!("{year}-{month}-{day}T00:00:00Z"))
}

fn list<'a>(value: &'a Value, path: &str) -> Read<&'a Vec<Value>> {
    value
        .pointer(path)
        .and_then(Value::as_array)
        .ok_or_else(|| format!("{path} is missing"))
}

fn hoyolab(source: &Source, page: &Value) -> Read<Vec<Item>> {
    let events = source.url.contains("&type=2&");
    Ok(list(page, "/data/list")?
        .iter()
        .filter_map(|entry| {
            let post = entry.get("post")?;
            let (id, title) = (text(post, "post_id")?, text(post, "subject")?);
            let category = if events {
                Category::Event
            } else {
                classify(title)
            };
            Some(Item {
                summary: summary(text(post, "desc").unwrap_or_default()),
                url: link(&format!("https://www.hoyolab.com/article/{id}")),
                image: text(post, "cover").and_then(link),
                published: seconds(post, "created_at"),
                starts: seconds(post, "event_start_date"),
                ends: seconds(post, "event_end_date"),
                ..item(source, category, format!("hoyolab:{id}"), title)
            })
        })
        .collect())
}

fn codes(source: &Source, page: &Value) -> Read<Vec<Item>> {
    let redeem = match source.game {
        "genshin" => Some("https://genshin.hoyoverse.com/en/gift?code="),
        "hsr" => Some("https://hsr.hoyoverse.com/gift?code="),
        "zzz" => Some("https://zenless.hoyoverse.com/redemption?code="),
        _ => None,
    };
    let items: Vec<Item> = list(page, "/codes")?
        .iter()
        .filter(|entry| text(entry, "status") == Some("OK"))
        .filter_map(|entry| {
            let code = text(entry, "code")?;
            // Spelling and case are kept; anything that is not a code is not.
            let valid = code.len() <= 40 && code.bytes().all(|b| b.is_ascii_alphanumeric());
            valid.then(|| Item {
                summary: shorten(
                    &line(text(entry, "rewards").unwrap_or_default())
                        .replace('*', " ×")
                        .replace(';', ", "),
                    400,
                ),
                url: redeem.and_then(|redeem| link(&format!("{redeem}{code}"))),
                ..item(source, Category::Code, code, code)
            })
        })
        .collect();
    // An empty answer would end every code at once.
    if items.is_empty() {
        Err("no codes were found".into())
    } else {
        Ok(items)
    }
}

fn steam(source: &Source, page: &Value) -> Read<Vec<Item>> {
    Ok(list(page, "/appnews/newsitems")?
        .iter()
        .filter_map(|entry| {
            let (id, title) = (text(entry, "gid")?, text(entry, "title")?);
            Some(Item {
                summary: summary(text(entry, "contents").unwrap_or_default()),
                url: text(entry, "url").and_then(link),
                published: seconds(entry, "date"),
                ..item(source, classify(title), format!("steam:{id}"), title)
            })
        })
        .collect())
}

fn between<'a>(text: &'a str, start: &str, end: &str) -> Option<&'a str> {
    let from = text.find(start)? + start.len();
    let to = text[from..].find(end)?;
    Some(&text[from..from + to])
}

fn riot(source: &Source, page: &str) -> Read<Vec<Item>> {
    let data = page
        .find("id=\"__NEXT_DATA__\"")
        .and_then(|at| between(&page[at..], ">", "</script>"))
        .ok_or("the page has no data")?;
    let data: Value = serde_json::from_str(data).map_err(|error| error.to_string())?;
    let base = reqwest::Url::parse(source.url).map_err(|error| error.to_string())?;
    let blades = list(&data, "/props/pageProps/page/blades")?;
    let cards = blades
        .iter()
        .find(|blade| text(blade, "type") == Some("articleCardGrid"))
        .ok_or("the page has no articles")?;
    Ok(list(cards, "/items")?
        .iter()
        .take(20)
        .filter_map(|entry| {
            let title = text(entry, "title")?;
            let url = entry
                .pointer("/action/payload/url")
                .and_then(Value::as_str)
                .and_then(|url| base.join(url).ok());
            // The part after the dot is the language.
            let id = entry
                .pointer("/analytics/contentId")
                .and_then(Value::as_str)
                .and_then(|id| id.split('.').next())
                .map(str::to_owned);
            let id = id.or_else(|| url.as_ref().map(|url| url.path().to_owned()))?;
            let category = match entry
                .pointer("/category/machineName")
                .and_then(Value::as_str)
            {
                Some("game_updates") => Category::Update,
                _ => classify(title),
            };
            Some(Item {
                summary: summary(
                    entry
                        .pointer("/description/body")
                        .and_then(Value::as_str)
                        .unwrap_or_default(),
                ),
                url: url.and_then(|url| link(url.as_str())),
                image: entry
                    .pointer("/media/url")
                    .and_then(Value::as_str)
                    .and_then(link),
                published: text(entry, "publishedAt").and_then(moment),
                ..item(source, category, format!("riot:{id}"), title)
            })
        })
        .collect())
}

/// The texts directly inside each `entry`, by the name of their element.
fn entries(xml: &str, entry: &str) -> Read<Vec<Vec<(String, String)>>> {
    let mut reader = Reader::from_str(xml);
    let (mut found, mut current, mut path) = (
        Vec::new(),
        None::<Vec<(String, String)>>,
        Vec::<String>::new(),
    );
    loop {
        match reader
            .read_event()
            .map_err(|error| format!("not XML: {error}"))?
        {
            Event::Start(tag) => {
                let name = tag.name().as_ref().to_owned();
                if name == entry {
                    current = Some(Vec::new());
                    path.clear();
                } else if let Some(fields) = &mut current {
                    if path.is_empty() {
                        fields.push((name.clone(), String::new()));
                    }
                    path.push(name);
                }
            }
            Event::End(tag) => {
                if tag.name().as_ref() == entry {
                    found.extend(current.take());
                    if found.len() >= 20 {
                        break;
                    }
                } else {
                    path.pop();
                }
            }
            event @ (Event::Text(_) | Event::CData(_) | Event::GeneralRef(_)) => {
                let Some((_, value)) = current
                    .as_mut()
                    .filter(|_| path.len() == 1)
                    .and_then(|fields| fields.last_mut())
                else {
                    continue;
                };
                match event {
                    Event::Text(text) => value.push_str(&text),
                    Event::CData(text) => value.push_str(&text),
                    Event::GeneralRef(name) => {
                        value.push_str(&entities(&format!("&{};", &*name)));
                    }
                    _ => {}
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    Ok(found)
}

fn field<'a>(entry: &'a [(String, String)], name: &str) -> Option<&'a str> {
    entry
        .iter()
        .find(|(known, _)| known == name)
        .map(|(_, value)| value.trim())
        .filter(|value| !value.is_empty())
}

fn rss(source: &Source, page: &str) -> Read<Vec<Item>> {
    Ok(entries(page, "item")?
        .iter()
        .filter_map(|entry| {
            let (title, id) = (
                field(entry, "title")?,
                field(entry, "guid").or_else(|| field(entry, "link"))?,
            );
            let kind = field(entry, "category").unwrap_or_default();
            // WordPress adds a line about where the post appeared.
            let text = field(entry, "description").unwrap_or_default();
            let text = text.split("<p>The post <a").next().unwrap_or_default();
            Some(Item {
                summary: summary(text),
                url: field(entry, "link").and_then(link),
                published: field(entry, "pubDate")
                    .and_then(|date| jiff::fmt::rfc2822::parse(date).ok())
                    .map(|at| at.timestamp().as_second()),
                ..item(
                    source,
                    classify(&format!("{} {title}", line(kind))),
                    id,
                    title,
                )
            })
        })
        .collect())
}

/// Epic's status page lists downtime for updates, among other products.
fn fortnite(source: &Source, page: &str) -> Read<Vec<Item>> {
    let all = entries(page, "entry")?;
    if all.is_empty() {
        return Err("no entries were found".into());
    }
    let items: Vec<Item> = all
        .iter()
        .filter_map(|entry| {
            let (title, id) = (field(entry, "title")?, field(entry, "id")?);
            title.starts_with("Fortnite").then(|| Item {
                summary: summary(&entities(field(entry, "content").unwrap_or_default())),
                url: link("https://status.epicgames.com/history"),
                published: field(entry, "published").and_then(moment),
                ..item(source, Category::Update, id, title)
            })
        })
        .collect();
    if items.is_empty() {
        Err("Fortnite is not mentioned lately".into())
    } else {
        Ok(items)
    }
}

fn free_fire(source: &Source, page: &str) -> Read<Vec<Item>> {
    let mut items: Vec<Item> = Vec::new();
    for part in page.split("href=\"/vn/article/").skip(1) {
        let Some(id) = part
            .split(['/', '"'])
            .next()
            .filter(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()))
        else {
            continue;
        };
        let part = &part[..part.find("</a>").unwrap_or(part.len())];
        let inside = |class: &str| between(&part[part.find(class)?..], ">", "<");
        let Some(title) = inside("class=\"news-title\"") else {
            continue;
        };
        let identity = format!("ff:{id}");
        if items.iter().any(|known| known.identity == identity) {
            continue;
        }
        let published = inside("class=\"news-time\"").and_then(|date| {
            let mut date = date.trim().split('/');
            let (d, m, y) = (date.next()?, date.next()?, date.next()?);
            day(y, m, d)
        });
        let kind = inside("class=\"news-category\"").unwrap_or_default();
        items.push(Item {
            url: link(&format!("https://ff.garena.com/vn/article/{id}/")),
            image: between(part, "data-src=\"", "\"").and_then(link),
            published,
            ..item(
                source,
                classify(&format!("{kind} {title}")),
                identity,
                title,
            )
        });
    }
    Ok(items)
}

fn endfield(source: &Source, page: &str) -> Read<Vec<Item>> {
    for script in page.split("self.__next_f.push(").skip(1) {
        // `[1,"…"]`: the text is itself written as JSON.
        let mut values = serde_json::Deserializer::from_str(script).into_iter::<Value>();
        let Some(Ok(value)) = values.next() else {
            continue;
        };
        let Some(text_) = value
            .get(1)
            .and_then(Value::as_str)
            .filter(|text| text.contains("\"bulletins\":"))
        else {
            continue;
        };
        let start = text_.find("\"bulletins\":").unwrap_or_default() + "\"bulletins\":".len();
        let bulletins = serde_json::Deserializer::from_str(&text_[start..])
            .into_iter::<Value>()
            .next();
        let Some(Ok(Value::Array(bulletins))) = bulletins else {
            return Err("the list of bulletins cannot be read".into());
        };
        return Ok(bulletins
            .iter()
            .filter_map(|entry| {
                let (id, title) = (text(entry, "cid")?, text(entry, "title")?);
                Some(Item {
                    summary: summary(text(entry, "brief").unwrap_or_default()),
                    url: link(&format!("https://endfield.gryphline.com/en-us/news/{id}")),
                    image: text(entry, "cover").and_then(link),
                    published: seconds(entry, "displayTime"),
                    ..item(source, classify(title), format!("endfield:{id}"), title)
                })
            })
            .collect());
    }
    Err("the page has no bulletins".into())
}

fn epic(source: &Source, page: &Value) -> Read<Page> {
    let mut result = Page::default();
    for offer in list(page, "/data/Catalog/searchStore/elements")? {
        let (Some(id), Some(title)) = (text(offer, "id"), text(offer, "title")) else {
            continue;
        };
        let offers = |key: &str| -> Vec<(i64, i64)> {
            let groups = offer
                .pointer(&format!("/promotions/{key}"))
                .and_then(Value::as_array);
            groups
                .into_iter()
                .flatten()
                .filter_map(|group| group.get("promotionalOffers")?.as_array())
                .flatten()
                // A discount of 0 means that nothing is left to pay.
                .filter(|offer| {
                    offer
                        .pointer("/discountSetting/discountPercentage")
                        .and_then(Value::as_i64)
                        == Some(0)
                })
                .filter_map(|offer| {
                    Some((
                        moment(text(offer, "startDate")?)?,
                        moment(text(offer, "endDate")?)?,
                    ))
                })
                .collect()
        };
        result.known.extend(
            offers("upcomingPromotionalOffers")
                .iter()
                .flat_map(|(start, end)| [*start, *end]),
        );
        for (start, end) in offers("promotionalOffers") {
            result.known.extend([start, end]);
            let slug = [
                "/catalogNs/mappings/0/pageSlug",
                "/offerMappings/0/pageSlug",
                "/productSlug",
            ]
            .iter()
            .filter_map(|path| offer.pointer(path)?.as_str())
            .find(|slug| !slug.is_empty() && *slug != "[]");
            let url = slug.map_or_else(
                || "https://store.epicgames.com/free-games".into(),
                |slug| format!("https://store.epicgames.com/p/{slug}"),
            );
            let images = offer.get("keyImages").and_then(Value::as_array);
            let image = images
                .into_iter()
                .flatten()
                .find(|image| text(image, "type") == Some("OfferImageWide"));
            let about = text(offer, "description")
                .filter(|about| *about != title)
                .unwrap_or_default();
            result.items.push(Item {
                summary: summary(about),
                url: link(&url),
                image: image.and_then(|image| text(image, "url")).and_then(link),
                published: Some(start),
                starts: Some(start),
                ends: Some(end),
                ..item(
                    source,
                    Category::FreeGame,
                    format!("epic:{id}:{start}"),
                    title,
                )
            });
        }
    }
    if result.items.is_empty() && result.known.is_empty() {
        return Err("no promotions were found".into());
    }
    Ok(result)
}

/// Nothing for free is a normal answer here.
fn gog(source: &Source, page: &Value) -> Read<Vec<Item>> {
    let count = page
        .get("productCount")
        .and_then(Value::as_u64)
        .ok_or("the number of products is missing")?;
    let items: Vec<Item> = list(page, "/products")?
        .iter()
        // The shop's own filter is not trusted alone.
        .filter(|game| {
            game.pointer("/price/finalMoney/amount")
                .and_then(Value::as_str)
                .and_then(|price| price.parse::<f64>().ok())
                == Some(0.0)
        })
        .filter_map(|game| {
            let (id, title, slug) = (text(game, "id")?, text(game, "title")?, text(game, "slug")?);
            Some(Item {
                url: link(&format!("https://www.gog.com/en/game/{slug}")),
                image: text(game, "coverHorizontal").and_then(link),
                ..item(source, Category::FreeGame, format!("gog:{id}"), title)
            })
        })
        .collect();
    if count > 0 && items.is_empty() {
        Err("the products cannot be read".into())
    } else {
        Ok(items)
    }
}

fn minecraft_news(source: &Source, page: &Value) -> Read<Vec<Item>> {
    Ok(list(page, "/entries")?
        .iter()
        .take(20)
        .filter_map(|entry| {
            let (id, title) = (text(entry, "id")?, text(entry, "title")?);
            let mut date = text(entry, "date").unwrap_or_default().splitn(3, '-');
            Some(Item {
                summary: summary(text(entry, "text").unwrap_or_default()),
                url: text(entry, "readMoreLink").and_then(link),
                published: date
                    .next()
                    .zip(date.next())
                    .zip(date.next())
                    .and_then(|((y, m), d)| day(y, m, d)),
                ..item(source, classify(title), format!("minecraft:{id}"), title)
            })
        })
        .collect())
}

fn minecraft_patches(source: &Source, page: &Value) -> Read<Vec<Item>> {
    Ok(list(page, "/entries")?
        .iter()
        .filter(|entry| text(entry, "type") == Some("release"))
        .take(10)
        .filter_map(|entry| {
            let (id, title) = (text(entry, "id")?, text(entry, "title")?);
            Some(Item {
                summary: summary(text(entry, "shortText").unwrap_or_default()),
                url: link("https://www.minecraft.net/en-us/updates"),
                published: text(entry, "date").and_then(moment),
                ..item(
                    source,
                    Category::Update,
                    format!("minecraft-java:{id}"),
                    title,
                )
            })
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use himeko_core::bulletin::GAMES;

    use super::*;

    fn page(name: &str, body: &str) -> Read<Page> {
        read(
            SOURCES.iter().find(|source| source.name == name).unwrap(),
            body,
        )
    }

    #[test]
    fn every_game_has_a_source_or_a_reason() {
        let names: BTreeSet<_> = SOURCES.iter().map(|source| source.name).collect();
        assert_eq!(names.len(), SOURCES.len());
        for (game, _) in GAMES {
            let covered = SOURCES.iter().any(|source| source.game == *game);
            assert_ne!(covered, GAPS.iter().any(|(gap, ..)| gap == game), "{game}");
        }
        assert!(
            SOURCES
                .iter()
                .all(|source| GAMES.iter().any(|(game, _)| *game == source.game)
                    && source.url.starts_with("https://"))
        );
    }

    #[test]
    fn broken_answers_are_errors_and_never_news() {
        for source in SOURCES {
            for body in [
                "",
                "{}",
                "[]",
                "<html></html>",
                "null",
                "{\"data\":{\"list\":[]}}",
                "{\"codes\":[]}",
                "{\"entries\":[{}]}",
            ] {
                assert!(
                    read(source, body).is_err(),
                    "{} accepts {body}",
                    source.name
                );
            }
        }
    }

    #[test]
    fn hoyolab_posts() {
        let body = r#"{"data":{"list":[{"post":{"post_id":"12","subject":"Version 7.3 Update Details","desc":"A &amp; b","created_at":1797375606,"cover":"","event_start_date":"0","event_end_date":"1797999999"}},{"post":{}}]}}"#;
        let news = page("genshin-news", body).unwrap();
        let item = &news.items[0];
        assert_eq!(
            (news.items.len(), item.category, item.summary.as_str()),
            (1, Category::Update, "A & b")
        );
        assert_eq!(
            (item.starts, item.ends, &news.known),
            (None, Some(1_797_999_999), &vec![1_797_999_999])
        );
        assert_eq!(
            item.url.as_deref(),
            Some("https://www.hoyolab.com/article/12")
        );
        assert_eq!(
            page("genshin-events", body).unwrap().items[0].category,
            Category::Event
        );
    }

    #[test]
    fn codes_keep_their_spelling() {
        let body = r#"{"codes":[{"code":"aBC123","status":"OK","rewards":"Jade*50;Credit*1000"},{"code":"OLD","status":"NOT_OK","rewards":""},{"code":"x y<@1>","status":"OK"}]}"#;
        let codes = page("hsr-codes", body).unwrap();
        assert!(codes.complete && codes.items.len() == 1);
        assert_eq!(
            (
                codes.items[0].title.as_str(),
                codes.items[0].summary.as_str()
            ),
            ("aBC123", "Jade ×50, Credit ×1000")
        );
        assert_eq!(
            codes.items[0].url.as_deref(),
            Some("https://hsr.hoyoverse.com/gift?code=aBC123")
        );
    }

    #[test]
    fn steam_announcements() {
        let body = r#"{"appnews":{"newsitems":[{"gid":"9","title":"Holiday Event","contents":"<b>Hi</b> all","date":1798138958,"url":"javascript:alert(1)"}]}}"#;
        let item = &page("warframe-steam", body).unwrap().items[0];
        assert_eq!(
            (
                item.identity.as_str(),
                item.category,
                item.summary.as_str(),
                &item.url
            ),
            ("steam:9", Category::Event, "Hi all", &None)
        );
    }

    #[test]
    fn riot_articles() {
        let body = r#"<script id="__NEXT_DATA__" type="application/json">{"props":{"pageProps":{"page":{"blades":[{"type":"x"},{"type":"articleCardGrid","items":[{"title":"Notes","publishedAt":"2026-12-23T10:00:00.000Z","category":{"machineName":"game_updates"},"action":{"payload":{"url":"/vi-vn/news/a"}},"analytics":{"contentId":"ab-1.vi-vn"},"description":{"body":"<p>x</p>"}}]}]}}}}</script>"#;
        let item = &page("lol-news", body).unwrap().items[0];
        assert_eq!(
            (item.identity.as_str(), item.category),
            ("riot:ab-1", Category::Update)
        );
        assert_eq!(
            (item.url.as_deref(), item.published),
            (
                Some("https://www.leagueoflegends.com/vi-vn/news/a"),
                Some(1_798_020_000)
            )
        );
    }

    #[test]
    fn wordpress_feeds() {
        let body = r#"<?xml version="1.0"?><rss><channel><title>No</title><item><title>A &#8211; B &amp; C</title><link>https://lienquan.garena.vn/a/</link><pubDate>Sat, 26 Dec 2026 06:00:03 +0000</pubDate><category><![CDATA[Sự kiện]]></category><guid isPermaLink="false">https://lienquan.garena.vn/?p=1</guid><description><![CDATA[<p>Nội dung</p>
<p>The post <a href="x">A</a> appeared</p>]]></description></item></channel></rss>"#;
        let item = &page("lien-quan-news", body).unwrap().items[0];
        assert_eq!(
            (item.title.as_str(), item.summary.as_str(), item.category),
            ("A – B & C", "Nội dung", Category::Event)
        );
        assert_eq!(
            (item.identity.as_str(), item.published),
            ("https://lienquan.garena.vn/?p=1", Some(1_798_264_803))
        );
    }

    #[test]
    fn only_fortnite_is_taken_from_the_status_page() {
        let entry = |title: &str| {
            format!(
                "<entry><id>t:{title}</id><published>2026-12-17T10:47:17Z</published><title>{title}</title><content type=\"html\">&lt;p&gt;Done&lt;/p&gt;</content></entry>"
            )
        };
        let body = format!(
            "<feed>{}{}</feed>",
            entry("Rocket League: Downtime"),
            entry("Fortnite: Downtime for v44.10")
        );
        let items = page("fortnite-status", &body).unwrap().items;
        assert_eq!((items.len(), items[0].summary.as_str()), (1, "Done"));
        assert!(
            page(
                "fortnite-status",
                &format!("<feed>{}</feed>", entry("Rocket League"))
            )
            .is_err()
        );
    }

    #[test]
    fn free_fire_cards() {
        let card = r#"<a href="/vn/article/1773/" class="news-link"><img data-src="https://cdn.example.com/a.png"><span class="news-time" data-v-1>16/12/2026</span><span class="news-category">Sự Kiện</span><h4 class="news-title" data-v-1>LỄ HỘI TUYẾT </h4></a>"#;
        let items = page(
            "free-fire-news",
            &format!("{card}{card}<a href=\"/vn/article/x\">"),
        )
        .unwrap()
        .items;
        assert_eq!(
            (items.len(), items[0].title.as_str(), items[0].category),
            (1, "LỄ HỘI TUYẾT", Category::Event)
        );
        assert_eq!(items[0].published.map(|at| at % 86_400), Some(0));
    }

    #[test]
    fn endfield_bulletins() {
        let inner = r#"7:["$",{"bulletins":[{"cid":"5290","title":"Version Update","displayTime":1796958540,"cover":"https://web.example.com/a.jpg","brief":"Dear"}],"x":1}]"#;
        let body = format!(
            "<script>self.__next_f.push([1,\"a\"])</script><script>self.__next_f.push([1,{}])</script>",
            serde_json::to_string(inner).unwrap()
        );
        let item = &page("endfield-news", &body).unwrap().items[0];
        assert_eq!(
            (item.identity.as_str(), item.published),
            ("endfield:5290", Some(1_796_958_540))
        );
    }

    #[test]
    fn epic_gives_away_now_and_announces_later() {
        let offer = |id: &str, percent: u8, now: bool| {
            let dates = format!(
                r#"[{{"promotionalOffers":[{{"startDate":"2026-12-25T16:00:00.000Z","endDate":"2026-12-26T16:00:00.000Z","discountSetting":{{"discountPercentage":{percent}}}}}]}}]"#
            );
            let (current, later) = if now {
                (dates.as_str(), "[]")
            } else {
                ("[]", dates.as_str())
            };
            format!(
                r#"{{"id":"{id}","title":"{id}","description":"{id}","productSlug":"[]","promotions":{{"promotionalOffers":{current},"upcomingPromotionalOffers":{later}}}}}"#
            )
        };
        let body = format!(
            r#"{{"data":{{"Catalog":{{"searchStore":{{"elements":[{},{},{},{{"id":"n","title":"n","promotions":null}}]}}}}}}}}"#,
            offer("free", 0, true),
            offer("sale", 50, true),
            offer("later", 0, false)
        );
        let page = page("epic-free", &body).unwrap();
        assert_eq!(
            page.items
                .iter()
                .map(|item| item.title.as_str())
                .collect::<Vec<_>>(),
            ["free"]
        );
        assert_eq!(
            (page.items[0].ends, page.known.len()),
            (Some(1_798_300_800), 4)
        );
        assert_eq!(
            page.items[0].url.as_deref(),
            Some("https://store.epicgames.com/free-games")
        );
    }

    #[test]
    fn gog_may_have_nothing_for_free() {
        let empty = page("gog-free", r#"{"productCount":0,"products":[]}"#).unwrap();
        assert!(empty.items.is_empty() && empty.complete);
        let game = |price: &str| {
            format!(
                r#"{{"productCount":1,"products":[{{"id":"1","slug":"a","title":"A","price":{{"finalMoney":{{"amount":"{price}"}}}}}}]}}"#
            )
        };
        assert_eq!(page("gog-free", &game("0.00")).unwrap().items.len(), 1);
        assert!(page("gog-free", &game("1.49")).is_err());
    }

    #[test]
    fn minecraft_releases_without_snapshots() {
        let entry = |kind: &str| {
            format!(
                r#"{{"id":"{kind}","title":"Java {kind}","type":"{kind}","date":"2026-12-17T14:36:40.000Z","shortText":"x"}}"#
            )
        };
        let body = format!(
            r#"{{"entries":[{},{}]}}"#,
            entry("snapshot"),
            entry("release")
        );
        assert_eq!(page("minecraft-patches", &body).unwrap().items.len(), 1);
        let news = r#"{"entries":[{"id":"a","title":"Farm It","date":"2026-12-17","text":"y","readMoreLink":"https://www.minecraft.net/a"}]}"#;
        assert_eq!(
            page("minecraft-news", news).unwrap().items[0].published,
            Some(1_797_465_600)
        );
    }
}
