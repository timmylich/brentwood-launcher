use super::{Feed, Post};
use anyhow::{ensure, Context, Result};
use chrono::{DateTime, Utc};
use std::{
    fs,
    io::{Read, Write},
    path::Path,
    time::Duration,
};

use crate::hosts::{self, SITE, TELEGRAM};
const CACHE: &str = "news.json";

fn between<'a>(s: &'a str, start: &str, end: &str) -> Option<&'a str> {
    Some(s.split_once(start)?.1.split_once(end)?.0)
}

// Telegram wraps inline formatting, links and emoji in tags. Decode entities
// after removing markup so a literal &lt;...&gt; remains visible.
fn plain(html: &str) -> String {
    let mut text = String::new();
    for part in html.split('<') {
        if let Some((tag, tail)) = part.split_once('>') {
            if matches!(tag, "br" | "br/" | "br /") {
                text.push('\n');
            }
            text.push_str(tail);
        } else {
            text.push_str(part);
        }
    }
    let mut parts = text.trim().split('&');
    let mut out = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        let decoded = part.split_once(';').and_then(|(entity, tail)| {
            let ch = match entity {
                "amp" => '&',
                "quot" => '"',
                "apos" => '\'',
                "lt" => '<',
                "gt" => '>',
                "nbsp" => ' ',
                _ => {
                    let n = entity.strip_prefix('#')?;
                    let code = match n.strip_prefix('x') {
                        Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                        None => n.parse().ok()?,
                    };
                    char::from_u32(code)?
                }
            };
            Some((ch, tail))
        });
        if let Some((ch, tail)) = decoded {
            out.push(ch);
            out.push_str(tail);
        } else {
            out.push('&');
            out.push_str(part);
        }
    }
    out.chars().take(4096).collect()
}

fn telegram_cover(message: &str) -> Option<String> {
    message
        .split("class=\"tgme_widget_message_")
        .skip(1)
        .find_map(|part| {
            let class = part.split([' ', '"']).next()?;
            if !matches!(class, "photo_wrap" | "video_thumb") {
                return None;
            }
            let tag = part.split_once('>')?.0;
            let url = between(tag, "background-image:url('", "'")?;
            hosts::telegram_image(url).then(|| url.to_owned())
        })
}

fn telegram(html: &str) -> Vec<Post> {
    let mut posts: Vec<_> = html
        .split("data-post=\"")
        .skip(1)
        .filter_map(|part| {
            let (channel, part) = part.split_once('/')?;
            if channel != hosts::HANDLE.trim_start_matches('@') {
                return None;
            }
            let (id, message) = part.split_once('"')?;
            let id = id.parse::<u64>().ok().filter(|id| *id > 0)?;
            let (message, date) = message.split_once("tgme_widget_message_date")?;
            let cover = telegram_cover(message)?;
            let time = between(date, "<time datetime=\"", "\"")?;
            let published_at = DateTime::parse_from_rfc3339(time).ok()?.timestamp();
            // A quoted document uses the same base class as the caption,
            // but its filename is marked js-message_reply_text (post 6026).
            let text = message
                .split("tgme_widget_message_text")
                .skip(1)
                .find_map(|part| {
                    let (attrs, body) = part.split_once('>')?;
                    if attrs.contains("js-message_reply_text") {
                        return None;
                    }
                    Some(plain(body.split_once("</div>")?.0))
                })?;
            if text.is_empty() {
                return None;
            }
            Some(Post {
                id,
                text,
                published_at,
                cover,
                texture: Default::default(),
            })
        })
        .collect();
    posts.sort_by_key(|p| std::cmp::Reverse(p.id));
    posts.dedup_by_key(|p| p.id);
    posts
}

fn site(html: &str) -> Vec<Post> {
    // Only accept official post links from the site's rendered InfoCards.
    // The cards have no publication date. Never invent one from the fetch time.
    html.split(&format!("href=\"{}/", hosts::CHANNEL))
        .skip(1)
        .filter_map(|part| {
            let (id, card) = part.split_once('"')?;
            let id = id.parse::<u64>().ok().filter(|id| *id > 0)?;
            let card = card.split_once("</a>")?.0;
            let title = plain(between(card, "<h3", "</h3>")?.split_once('>')?.1);
            if title.is_empty() {
                return None;
            }
            let summary = between(card, "<p ", "</p>")
                .and_then(|s| s.split_once('>'))
                .map(|(_, body)| plain(body))
                .unwrap_or_default();
            let cover = between(card, "<img src=\"", "\"")
                .filter(|url| hosts::site_image(url))?
                .to_owned();
            Some(Post {
                id,
                text: format!("{title}\n{summary}"),
                published_at: 0,
                cover,
                texture: Default::default(),
            })
        })
        .collect()
}

// The site shows only a few cards without dates. Add them to the saved posts, never replace those.
fn merge(mut saved: Vec<Post>, cards: Vec<Post>) -> Vec<Post> {
    saved.extend(cards);
    saved.sort_by_key(|p| std::cmp::Reverse(p.id));
    saved.dedup_by_key(|p| p.id);
    saved.truncate(10);
    saved
}

fn fetch_posts(url: &str, parse: fn(&str) -> Vec<Post>) -> Result<Vec<Post>> {
    let client = hosts::direct()?;
    let send = || {
        client
            .get(url)
            .header("Accept", "text/html")
            .header(
                "User-Agent",
                concat!("Brentwood-Launcher/", env!("CARGO_PKG_VERSION")),
            )
            .timeout(Duration::from_secs(12))
            .send()
    };
    let started = std::time::Instant::now();
    let first = send();
    let retry = match &first {
        Ok(response) => response.status().is_server_error(),
        Err(e) => (e.is_connect() || e.is_timeout()) && started.elapsed() < hosts::QUICK,
    };
    let response = if retry {
        std::thread::sleep(Duration::from_millis(300));
        send()?
    } else {
        first?
    };
    hosts::check_status(&response)?;
    let mut html = String::new();
    response
        .error_for_status()?
        .take(4_000_001)
        .read_to_string(&mut html)?;
    ensure!(html.len() <= 4_000_000, "HTML exceeds 4 MB");
    let mut posts = parse(&html);
    posts.truncate(10);
    ensure!(!posts.is_empty(), "no readable official posts in HTML");
    Ok(posts)
}

pub(super) fn log(home: &Path, message: impl std::fmt::Display) {
    let path = home.join("news.log");
    if fs::metadata(&path).is_ok_and(|m| m.len() > 128 * 1024) {
        let _ = fs::rename(&path, home.join("news.old.log"));
    }
    if let Ok(mut file) = fs::OpenOptions::new().create(true).append(true).open(path) {
        // News and events can fail concurrently. Append each record in one write.
        let line = format!("{} {message}\n", Utc::now().to_rfc3339());
        let _ = file.write_all(line.as_bytes());
    }
}

fn save(home: &Path, posts: &[Post]) -> Result<()> {
    let tmp = home.join(format!("news-{}.tmp", std::process::id()));
    fs::write(&tmp, serde_json::to_vec(posts)?)?;
    fs::rename(tmp, home.join(CACHE))?;
    Ok(())
}

impl Feed {
    pub fn cached(home: &Path) -> Option<Self> {
        let file = fs::File::open(home.join(CACHE)).ok()?;
        let mut posts: Vec<Post> = serde_json::from_reader(file.take(2_000_000)).ok()?;
        posts.retain(|p| hosts::telegram_image(&p.cover) || hosts::site_image(&p.cover));
        (!posts.is_empty() && posts.len() <= 10).then_some(Self {
            posts,
            stale: true,
            pending: true,
            ..Default::default()
        })
    }

    pub(super) fn news(home: &Path) -> Result<Vec<Post>> {
        let posts = fetch_posts(TELEGRAM, telegram).or_else(|err| {
            log(home, format_args!("Telegram: {err:#}. Trying {SITE}"));
            let cards = fetch_posts(SITE, site).context("InfoCards")?;
            let saved = Self::cached(home).map_or(vec![], |feed| feed.posts);
            Ok::<_, anyhow::Error>(merge(saved, cards))
        })?;
        if let Err(err) = save(home, &posts) {
            log(home, format_args!("saving {CACHE}: {err:#}"));
        }
        Ok(posts)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_attached_media_counts_even_on_a_short_page() {
        let posts = telegram(
            r#"
            <div data-post="brentwood_official/6079">
            <div class="tgme_widget_message_grouped_wrap">
            <a class="tgme_widget_message_photo_wrap grouped_media_wrap blured js-message_photo" style="left:0px;background-image:url('https://cdn4.telesco.pe/file/a')"></a>
            <a class="tgme_widget_message_photo_wrap grouped_media_wrap" style="background-image:url('https://cdn4.telesco.pe/file/b')"></a></div>
            <div class="tgme_widget_message_text js-message_text"><b>Сбор&#33;</b><br/>A &amp; B &#x41;</div>
            <a class="tgme_widget_message_date"><time datetime="2026-12-10T11:00:00+03:00"></time></a></div>
            <div data-post="brentwood_official/6080">
            <i class="tgme_widget_message_video_thumb" style="background-image:url('https://cdn4.telesco.pe/file/video')"></i>
            <div class="tgme_widget_message_text js-message_text">Видео</div>
            <a class="tgme_widget_message_date"><time datetime="2026-12-10T12:00:00+03:00"></time></a></div>
            <div data-post="brentwood_official/6092">
            <div class="tgme_widget_message_text js-message_text">Только текст</div>
            <a class="tgme_widget_message_date"><time datetime="2026-12-11T11:00:00+03:00"></time></a></div>
            <div data-post="brentwood_official/6093">
            <a class="tgme_widget_message_reply"><i style="background-image:url('https://cdn4.telesco.pe/file/reply')"></i></a>
            <div class="tgme_widget_message_text js-message_text">Ссылка</div>
            <a class="tgme_widget_message_link_preview"><i style="background-image:url('https://cdn4.telesco.pe/file/link')"></i></a>
            <a class="tgme_widget_message_date"><time datetime="2026-12-11T11:00:00+03:00"></time></a></div>
            <div data-post="brentwood_official/6120">
            <i class="tgme_widget_message_user_photo" style="background-image:url('https://cdn4.telesco.pe/file/avatar')"></i>
            <div class="tgme_widget_message_text js-message_text">pinned a file<i class="emoji" style="background-image:url('https://cdn4.telesco.pe/file/emoji')"></i></div>
            <a class="tgme_widget_message_date"><time datetime="2026-12-12T11:00:00+03:00"></time></a></div>
            <div data-post="sfrp_official/7">
            <a class="tgme_widget_message_photo_wrap" style="background-image:url('https://cdn4.telesco.pe/file/old')"></a>
            <div class="tgme_widget_message_text js-message_text">Старый канал</div>
            <a class="tgme_widget_message_date"><time datetime="2026-12-13T11:00:00+03:00"></time></a></div>
        "#,
        );
        assert_eq!(posts.len(), 2);
        assert_eq!(posts[0].cover, "https://cdn4.telesco.pe/file/video");
        assert_eq!(posts[1].id, 6079);
        assert_eq!(posts[1].cover, "https://cdn4.telesco.pe/file/a");
        assert_eq!(posts[1].text, "Сбор!\nA & B A");
        assert!(telegram("<html>blocked</html>").is_empty());
    }

    #[test]
    fn quoted_documents_and_attachments_keep_the_post_caption() {
        let posts = telegram(
            r#"
            data-post="brentwood_official/6026"
            <a class="tgme_widget_message_photo_wrap" style="background-image:url('https://cdn4.telesco.pe/file/6026')"></a>
            <div class="tgme_widget_message_text js-message_reply_text" dir="auto">sfrp64.apk</div>
            </a><div class="tgme_widget_message_text js-message_text" dir="auto"><b>МОБИЛЬНЫЙ ЛАУНЧЕР</b><br/>Описание</div>
            tgme_widget_message_date"><time datetime="2026-12-10T11:00:00+03:00">
            data-post="brentwood_official/6025"
            <a class="tgme_widget_message_photo_wrap" style="background-image:url('https://cdn4.telesco.pe/file/6025')"></a>
            <div class="tgme_widget_message_document_title">patch.zip</div>
            <div class="tgme_widget_message_text js-message_text">Обновление</div>
            tgme_widget_message_date"><time datetime="2026-12-09T11:00:00+03:00">
            data-post="brentwood_official/6024"
            <a class="tgme_widget_message_photo_wrap" style="background-image:url('https://cdn4.telesco.pe/file/6024')"></a>
            <div class="tgme_widget_message_text js-message_reply_text">file.txt</div>
            tgme_widget_message_date"><time datetime="2026-12-08T11:00:00+03:00">
        "#,
        );
        assert_eq!(posts.len(), 2);
        assert_eq!(posts[0].parts(), ("МОБИЛЬНЫЙ ЛАУНЧЕР", "Описание"));
        assert_eq!(posts[1].text, "Обновление");
        assert!(posts[0].published_at > posts[1].published_at);
    }

    #[test]
    fn site_accepts_only_linked_official_cards_without_fabricating_dates() {
        let posts = site(
            r#"<a href="https://t.me/brentwood_official/12"><img src="https://bw-p.net/storage/info-cards/test.jpg"><h3 class="title">Игра</h3><p class="text">Описание</p></a>
            <a href="https://t.me/sfrp_official/13"><img src="https://bw-p.net/storage/info-cards/test.jpg"><h3>Старый канал</h3></a>
            <a href="https://t.me/brentwood_official/14"><h3>Нет фото</h3></a>"#,
        );
        assert_eq!(posts.len(), 1);
        assert_eq!(posts[0].text, "Игра\nОписание");
        assert_eq!(posts[0].id, 12);
        assert_eq!(posts[0].published_at, 0);
    }

    #[test]
    fn failed_refresh_preserves_cached_news() -> Result<()> {
        let home = std::env::temp_dir().join(format!("sfrp-news-{}", std::process::id()));
        fs::create_dir(&home)?;
        let posts = site(
            r#"<a href="https://t.me/brentwood_official/42"><img src="https://bw-p.net/storage/info-cards/test.jpg"><h3>Новости</h3></a><a href="https://t.me/brentwood_official/43"><h3>Нет фото</h3></a>"#,
        );
        assert_eq!(posts.len(), 1);
        for flag in ["", r#""brentwood":false,"#] {
            let old = format!(
                r#"[{{{flag}"id":42,"text":"old","published_at":0,"cover":"https://cdn4.telesco.pe/file/old"}}]"#
            );
            fs::write(home.join(CACHE), old)?;
            assert!(Feed::cached(&home).is_none());
        }
        let card = |id, text: &str| {
            site(&format!(
                r#"<a href="https://t.me/brentwood_official/{id}"><img src="https://bw-p.net/storage/info-cards/test.jpg"><h3>{text}</h3></a>"#
            ))
        };
        let mut merged = card(41, "Сохранено");
        merged.extend(card(42, "Сохранено"));
        let merged = merge(
            merged,
            [card(43, "Сайт"), card(42, "Сайт")]
                .into_iter()
                .flatten()
                .collect(),
        );
        assert_eq!(
            merged.iter().map(|p| p.id).collect::<Vec<_>>(),
            [43, 42, 41]
        );
        assert!(merged[1].text.starts_with("Сохранено"));
        save(&home, &posts)?;
        let mut cached = Feed::cached(&home).unwrap();
        assert!(cached.stale);
        assert_eq!(cached.posts.len(), 1);
        let slot = std::sync::OnceLock::from(None);
        cached.posts[0].texture.set(std::sync::Arc::new(slot)).ok();
        assert!(cached.pictured().0.is_empty());
        let mut failed = Feed::default();
        failed.keep_saved(&mut cached);
        assert!(failed.stale);
        assert_eq!(failed.posts[0].id, 42);
        fs::write(home.join(CACHE), b"invalid")?;
        assert!(Feed::cached(&home).is_none());
        fs::remove_file(home.join(CACHE))?;
        fs::remove_dir(home)?;
        Ok(())
    }

    #[test]
    #[ignore = "live public feeds"]
    fn public_feeds() -> Result<()> {
        let posts = fetch_posts(TELEGRAM, telegram)?;
        println!(
            "{TELEGRAM}: {:?}",
            posts.iter().map(|p| p.id).collect::<Vec<_>>()
        );
        super::super::fetch(&posts[0].cover)?;
        Ok(())
    }
}
