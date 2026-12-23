//! Backgrounds follow the hero carousel of the site. The embedded scenes are the offline fallback.
use crate::{bonus, hosts, ui};
use anyhow::{ensure, Result};
use eframe::egui::{ColorImage, Context, TextureHandle, TextureOptions};
use std::{collections::BTreeSet, fs, io::Read, path::Path, time::Duration};

const DIR: &str = "storage/hero-images/";
const LIMIT: usize = 12;

/// File names in carousel order. The page lists them in an attribute as escaped JSON.
fn names(html: &str) -> Vec<String> {
    let text = html
        .replace("\\u0022", "\"")
        .replace("&quot;", "\"")
        .replace('\\', "");
    let mut names: Vec<String> = Vec::new();
    for part in text.split(DIR).skip(1) {
        let end = part
            .find(|c: char| !c.is_ascii_alphanumeric() && !"._-".contains(c))
            .unwrap_or(part.len());
        let name = &part[..end];
        let known = [".webp", ".jpg", ".jpeg", ".png"]
            .iter()
            .any(|ext| name.to_ascii_lowercase().ends_with(ext));
        if known
            && !name.starts_with('.')
            && name.len() <= 120
            && !names.iter().any(|n| n.eq_ignore_ascii_case(name))
        {
            names.push(name.into());
        }
    }
    names.truncate(LIMIT);
    names
}

fn get(url: &str, timeout: Duration, limit: u64) -> Result<Vec<u8>> {
    let response = hosts::direct()?.get(url).timeout(timeout).send()?;
    hosts::check_status(&response)?;
    let mut data = Vec::new();
    response.take(limit + 1).read_to_end(&mut data)?;
    ensure!(data.len() as u64 <= limit, "Слишком большой файл");
    Ok(data)
}

fn decode(bytes: &[u8]) -> Result<image::DynamicImage> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(128 << 20);
    reader.limits(limits);
    Ok(reader.decode()?)
}

/// Fill 16:9, soften slightly and apply the photo grade of the brand (docs/imagery.md).
fn scene(ctx: &Context, bytes: &[u8]) -> Result<TextureHandle> {
    let mut image = decode(bytes)?
        .resize_to_fill(960, 540, image::imageops::FilterType::Triangle)
        .blur(0.8)
        .into_rgb8();
    ui::warm(&mut image, 3);
    Ok(ctx.load_texture(
        "backdrop",
        ColorImage::from_rgb([960, 540], &image),
        TextureOptions::LINEAR,
    ))
}

fn index(home: &Path) -> Vec<String> {
    let mut names: Vec<String> = bonus::safe(home, "hero/index.json")
        .ok()
        .and_then(|path| fs::read(path).ok())
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    names.truncate(LIMIT);
    names
}

/// Brightness of the loading screen, `edge` is 0 in the middle and 1 in the corners.
pub fn light(edge: f32, dim: u8) -> f32 {
    let dim = dim.min(100) as f32 / 100.;
    (1. - 0.4 * dim) * (1. - (1.05 * dim).min(0.9) * edge * (2. - edge))
}

/// Darken the loading screen, more towards the corners.
fn shade(image: &mut image::RgbImage, dim: u8) {
    let (width, height) = (image.width() as f32, image.height() as f32);
    for (x, y, pixel) in image.enumerate_pixels_mut() {
        let (dx, dy) = (2. * x as f32 / width - 1., 2. * y as f32 / height - 1.);
        // 0 in the middle, 1 in the corners.
        let edge = ((dx * dx + dy * dy) / 2.).clamp(0., 1.);
        let light = light(edge, dim);
        for channel in &mut pixel.0 {
            *channel = (*channel as f32 * light) as u8;
        }
    }
}

/// Put a random site scene on the loading screen of the next game start.
/// The marker holds the hash of our own picture, so a player's one is never replaced.
pub fn loading_screen(home: &Path, game: &Path, dim: u8) -> Result<()> {
    if game.as_os_str().is_empty() || !bonus::safe(game, "CustomLoadScreen.asi")?.is_file() {
        return Ok(());
    }
    let target = bonus::safe(game, "CustomLoadScreen.png")?;
    let marker = bonus::safe(game, "CustomLoadScreen.sfrp")?;
    let current = bonus::hash(&fs::read(&target)?);
    if fs::read_to_string(&marker)?.trim() != current {
        return Ok(());
    }
    // The default scene of the site is too soft for the whole screen.
    let mut names = index(home);
    names.retain(|n| !n.contains("ls-sunset"));
    ensure!(!names.is_empty(), "Нет картинок");
    let seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .subsec_micros() as usize;
    let name = &names[seed % names.len()];
    // The plugin stretches the picture, so prepare it for the shape of the display.
    let (width, height) = crate::window::screen();
    let mut image = decode(&fs::read(bonus::safe(home, &format!("hero/{name}"))?)?)?
        .resize_to_fill(width, height, image::imageops::FilterType::Lanczos3)
        .unsharpen(1.2, 2)
        .into_rgb8();
    ui::warm(&mut image, 3);
    shade(&mut image, dim);
    let mut png = Vec::new();
    image.write_with_encoder(image::codecs::png::PngEncoder::new(&mut png))?;
    // Replace the picture first: a stale marker only means "leave the picture alone".
    bonus::atomic(&target, &png)?;
    bonus::atomic(&marker, bonus::hash(&png).as_bytes())
}

fn load(ctx: &Context, home: &Path, names: &[String]) -> Result<Vec<TextureHandle>> {
    names
        .iter()
        .map(|name| scene(ctx, &fs::read(bonus::safe(home, &format!("hero/{name}"))?)?))
        .collect()
}

/// Show the saved scenes at once, then check the site and download only new files.
pub fn refresh(ctx: &Context, home: &Path, show: impl Fn(Vec<TextureHandle>)) -> Result<()> {
    let mut saved = index(home);
    match load(ctx, home, &saved) {
        Ok(scenes) if !scenes.is_empty() => show(scenes),
        _ => saved.clear(),
    }
    let listed = hosts::fallback(hosts::SITE, |url, timeout| {
        let html = get(url, timeout.max(Duration::from_secs(6)), 4_000_000)?;
        let names = names(&String::from_utf8_lossy(&html));
        ensure!(!names.is_empty(), "На сайте нет фоновых картинок");
        Ok(names)
    })?;
    if listed == saved {
        return Ok(());
    }
    let mut ready = Vec::new();
    for name in listed {
        let path = bonus::safe(home, &format!("hero/{name}"))?;
        // Uploads get a new name, so a saved file is never outdated.
        if !path.is_file() {
            let url = format!("{}{DIR}{name}", hosts::SITE);
            let file = hosts::fallback(&url, |url, _| {
                let data = get(url, Duration::from_secs(20), 12_000_000)?;
                ensure!(image::guess_format(&data).is_ok(), "Не картинка");
                Ok(data)
            });
            // One broken upload must not hide the rest.
            let Ok(data) = file else { continue };
            bonus::atomic(&path, &data)?;
        }
        if scene(ctx, &fs::read(&path)?).is_ok() {
            ready.push(name);
        } else {
            let _ = fs::remove_file(path);
        }
    }
    ensure!(!ready.is_empty(), "Фоны недоступны");
    show(load(ctx, home, &ready)?);
    bonus::atomic(
        &bonus::safe(home, "hero/index.json")?,
        &serde_json::to_vec(&ready)?,
    )?;
    let keep: BTreeSet<_> = ready.into_iter().collect();
    for old in saved.iter().filter(|n| !keep.contains(*n)) {
        let _ = fs::remove_file(bonus::safe(home, &format!("hero/{old}"))?);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn carousel_names() {
        let page = r#"x-data="heroCarousel(2, JSON.parse('[{\u0022src\u0022:\u0022https:\\\/\\\/bw-p.net\\\/storage\\\/hero-images\\\/a-1.webp\u0022,\u0022caption\u0022:\u0022x\u0022},{\u0022src\u0022:\u0022https:\\\/\\\/bw-p.net\\\/storage\\\/hero-images\\\/b_2.jpg\u0022}]'))"
            <img src="https://bw-p.net/storage/hero-images/a-1.webp">
            <img src="/storage/hero-images/../../secret.png"><img src="/storage/hero-images/run.exe">"#;
        assert_eq!(names(page), ["a-1.webp", "b_2.jpg"]);
        assert!(names("<title>Brentwood Project</title>").is_empty());
    }

    #[test]
    fn vignette_darkens_corners_most() {
        let mut image = image::RgbImage::from_pixel(101, 61, image::Rgb([200; 3]));
        shade(&mut image, 60);
        let at = |x, y| image.get_pixel(x, y).0[0];
        assert_eq!(at(50, 30), 151);
        assert!(at(0, 0) < at(0, 30) && at(0, 30) < at(50, 30) && at(0, 0) > 40);
        assert_eq!(light(1., 0), 1.);
    }

    #[test]
    #[ignore = "live site"]
    fn live_scenes() -> Result<()> {
        let home = std::env::temp_dir().join(format!("hero-{}", std::process::id()));
        fs::create_dir(&home)?;
        let ctx = Context::default();
        let shown = std::cell::RefCell::new(Vec::new());
        refresh(&ctx, &home, |s| shown.borrow_mut().push(s.len()))?;
        refresh(&ctx, &home, |s| shown.borrow_mut().push(s.len()))?;
        println!("{shown:?} {:?}", index(&home));
        let game = home.join("game");
        fs::create_dir(&game)?;
        loading_screen(&home, &game, 60)?; // No plugin, nothing to do.
        fs::write(game.join("CustomLoadScreen.asi"), b"")?;
        fs::write(game.join("CustomLoadScreen.png"), b"default")?;
        fs::write(game.join("CustomLoadScreen.sfrp"), bonus::hash(b"default"))?;
        let start = std::time::Instant::now();
        loading_screen(&home, &game, 60)?;
        println!("{} ms", start.elapsed().as_millis());
        let ours = fs::read(game.join("CustomLoadScreen.png"))?;
        assert_eq!(decode(&ours)?.width(), crate::window::screen().0);
        fs::write(game.join("CustomLoadScreen.png"), b"player")?;
        loading_screen(&home, &game, 60)?;
        assert_eq!(fs::read(game.join("CustomLoadScreen.png"))?, b"player");
        assert!(shown.borrow().len() == 2 && shown.borrow()[0] == shown.borrow()[1]);
        fs::remove_dir_all(home)?;
        Ok(())
    }
}
