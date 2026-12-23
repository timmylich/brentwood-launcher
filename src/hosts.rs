//! Public links, protocol endpoints and the temporary domain migration policy.
use anyhow::{ensure, Context, Result};
use reqwest::blocking::Client;
use std::{io::Read, net::ToSocketAddrs, time::Duration};

pub const SERVER: &str = "play.bw-p.net:7777";
pub const OLD_SERVER: &str = "play.sf-rp.com:7777";
pub const SITE: &str = "https://bw-p.net/";
pub const OLD_SITE: &str = "https://sf-rp.com/";
pub const LABEL: &str = "bw-p.net";
pub const FORUM: &str = "https://f.bw-p.net/";
pub const CABINET: &str = "https://bw-p.net/cabinet";
pub const EVENTS: &str = "https://api.bw-p.net/launcher/events";
pub const VK: &str = "https://vk.ru/brentwood_official";
pub const CHANNEL: &str = "https://t.me/brentwood_official";
pub const SUBMIT: &str = "https://t.me/brentwood_official?direct";
pub const OLD_CHANNEL: &str = "https://t.me/sfrp_official";
pub const TELEGRAM: &str = "https://t.me/s/brentwood_official";
pub const OLD_TELEGRAM: &str = "https://t.me/s/sfrp_official";
pub const HANDLE: &str = "@brentwood_official";
pub const OMP: &str =
    "https://github.com/openmultiplayer/launcher/releases/download/v1.7.0/omp-launcher.exe";
pub const SAMP: &str = "https://github.com/RinatNamazov/SampConsoleLauncher/releases/download/v1.1.0/samp_launcher.zip";
const DL: &str = "https://dl.bw-p.net/";
pub const QUICK: Duration = Duration::from_secs(2);

pub fn download(path: &str) -> String {
    format!("{DL}{path}")
}

pub fn post(brentwood: bool, id: u64) -> String {
    format!("{}/{id}", if brentwood { CHANNEL } else { OLD_CHANNEL })
}

pub fn telegram_image(url: &str) -> bool {
    reqwest::Url::parse(url).is_ok_and(|u| {
        u.scheme() == "https" && u.host_str().is_some_and(|h| h.ends_with(".telesco.pe"))
    })
}

pub fn site_image(url: &str) -> Option<String> {
    let path = url
        .strip_prefix(OLD_SITE)
        .or_else(|| url.strip_prefix(SITE))?;
    path.starts_with("storage/info-cards/")
        .then(|| format!("{SITE}{path}"))
}

pub fn legacy(url: &str) -> Option<String> {
    [DL, SITE, FORUM, EVENTS]
        .iter()
        .any(|base| url.starts_with(base))
        .then(|| url.replacen("bw-p.net", "sf-rp.com", 1))
}

pub fn fallback<T>(url: &str, mut request: impl FnMut(&str, Duration) -> Result<T>) -> Result<T> {
    match request(url, QUICK) {
        Err(e) => request(&legacy(url).ok_or(e)?, Duration::from_secs(12)),
        ok => ok,
    }
}

pub fn direct() -> Result<Client> {
    Ok(Client::builder()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(3600))
        .build()?)
}

pub fn check_status(response: &reqwest::blocking::Response) -> Result<()> {
    ensure!(response.status().is_success(), "HTTP {}", response.status());
    Ok(())
}

pub fn binary(response: &reqwest::blocking::Response) -> Result<()> {
    check_status(response)?;
    let mime = response
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();
    ensure!(!mime.contains("html"), "Вместо файла получена веб-страница");
    Ok(())
}

fn project_page(html: &str) -> bool {
    let s = html.to_lowercase();
    (s.contains("brentwood project") || s.contains("brentwood_official"))
        && !s.contains("domain for sale")
        && !s.contains("parking")
}

// Probe away from the render thread. A 200 response alone can be a parked domain.
pub fn open(ctx: &eframe::egui::Context, url: &'static str) {
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let probe = || -> Result<()> {
            let r = direct()?.get(url).timeout(QUICK).send()?;
            check_status(&r)?;
            let mut html = Vec::new();
            r.take(256 * 1024).read_to_end(&mut html)?;
            ensure!(project_page(&String::from_utf8_lossy(&html)));
            Ok(())
        };
        let mut link = url.to_owned();
        if let Some(old) = legacy(url) {
            if probe().is_err() {
                link = old;
            }
        }
        ctx.open_url(eframe::egui::OpenUrl::new_tab(link));
        ctx.request_repaint();
    });
}

fn resolve(host: &str, port: u16) -> Result<String> {
    Ok((host, port)
        .to_socket_addrs()
        .context("Не удалось определить IP сервера")?
        .find(|a| a.is_ipv4())
        .context("У сервера нет IPv4")?
        .ip()
        .to_string())
}

pub fn ip(host: &str, port: &str) -> Result<String> {
    server_ip(host, port, resolve)
}

fn server_ip(host: &str, port: &str, lookup: fn(&str, u16) -> Result<String>) -> Result<String> {
    if format!("{host}:{port}") == SERVER {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(lookup("play.bw-p.net", 7777));
        });
        if let Ok(Ok(ip)) = rx.recv_timeout(QUICK) {
            return Ok(ip);
        }
        return lookup("play.sf-rp.com", 7777);
    }
    lookup(host, port.parse()?)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_the_default_server_falls_back() {
        fn lookup(host: &str, port: u16) -> Result<String> {
            ensure!(host != "play.bw-p.net");
            Ok(format!("{host}:{port}"))
        }
        assert_eq!(
            server_ip("play.bw-p.net", "7777", lookup).unwrap(),
            OLD_SERVER
        );
        assert!(server_ip("play.bw-p.net", "7778", lookup).is_err());
        assert_eq!(
            server_ip("custom.example", "7777", lookup).unwrap(),
            "custom.example:7777"
        );
        assert_eq!(
            server_ip("play.bw-p.net", "7777", |_, _| Ok("new".into())).unwrap(),
            "new"
        );
    }
    #[test]
    fn fallback_order_and_parking() {
        for url in [SITE, CABINET, FORUM, EVENTS, &download("bonus/fps.zip")] {
            let mut attempts = vec![];
            let page = fallback(url, |s, _| {
                attempts.push(s.to_owned());
                ensure!(attempts.len() > 1);
                Ok(s.to_owned())
            })
            .unwrap();
            assert_eq!(attempts, [url, &page]);
            assert!(page.contains("sf-rp.com"));
        }
        assert!(!project_page("<title>bw-p.net</title>Domain for sale"));
        assert!(project_page("<title>Brentwood Project</title>"));
        assert!(legacy("https://bw-p.net.example/").is_none());
        assert_eq!(ip("127.0.0.1", "7777").unwrap(), "127.0.0.1");
    }
}
