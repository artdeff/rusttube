#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod certs;
mod models;
mod mpv_ffi;
mod player;
mod sponsorblock;
mod storage;
mod thumbnails;
mod ui;
mod youtube;

use eframe::egui;

fn main() -> eframe::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--self-test") {
        let code = run_self_test();
        std::process::exit(code);
    }

    let _ = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::INFO)
        .try_init();

    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Glow,
        viewport: egui::ViewportBuilder::default()
            .with_title("RustTube")
            .with_inner_size([1360.0, 820.0])
            .with_min_inner_size([860.0, 560.0]),
        ..Default::default()
    };

    eframe::run_native(
        "RustTube",
        options,
        Box::new(|cc| Ok(Box::new(app::RustTubeApp::new(cc)))),
    )
}

fn run_self_test() -> i32 {
    println!("=== RustTube Self-Test ===");
    let mut ok = true;

    // 1. libmpv
    match player::self_test_libmpv(None) {
        Ok(info) => println!("[OK] libmpv : {info}"),
        Err(e) => {
            println!("[FAIL] libmpv : {e}");
            ok = false;
        }
    }

    let rt = match tokio::runtime::Runtime::new() {
        Ok(r) => r,
        Err(e) => {
            println!("[FAIL] tokio runtime : {e}");
            return 1;
        }
    };

    let client = youtube::build_http_client();

    // 2. yt-dlp
    match rt.block_on(youtube::check_ytdlp_version("yt-dlp")) {
        Ok(ver) => println!("[OK] yt-dlp : version {ver}"),
        Err(e) => {
            println!("[FAIL] yt-dlp : {e}");
            ok = false;
        }
    }

    // 3. Recherche YouTube + 4. Résolution de flux yt-dlp
    match rt.block_on(youtube::search_videos(&client, "rust programming", "yt-dlp")) {
        Ok(items) if !items.is_empty() => {
            println!(
                "[OK] Recherche YouTube : {} résultats (1er : {})",
                items.len(),
                items[0].title
            );
            match rt.block_on(youtube::resolve_stream(
                &items[0].id,
                models::QualityPreset::P720,
                "yt-dlp",
                None,
            )) {
                Ok(stream) => {
                    println!(
                        "[OK] Résolution flux yt-dlp : {} (audio séparé : {})",
                        stream.title,
                        stream.audio_url.is_some()
                    );
                }
                Err(e) => {
                    println!("[FAIL] Résolution flux yt-dlp : {e}");
                    ok = false;
                }
            }
        }
        Ok(_) => {
            println!("[FAIL] Recherche YouTube : 0 résultat");
            ok = false;
        }
        Err(e) => {
            println!("[FAIL] Recherche YouTube : {e}");
            ok = false;
        }
    }

    // 4. API SponsorBlock
    let cats = vec!["sponsor".to_string(), "intro".to_string()];
    match rt.block_on(sponsorblock::fetch_segments(&client, "dQw4w9WgXcQ", &cats)) {
        Ok(segs) => println!("[OK] SponsorBlock API : {} segment(s) retourné(s)", segs.len()),
        Err(e) => {
            println!("[FAIL] SponsorBlock API : {e}");
            ok = false;
        }
    }

    if ok {
        println!("=== Tous les tests sont passés ===");
        0
    } else {
        println!("=== Certains tests ont échoué ===");
        1
    }
}
