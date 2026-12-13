//! The page, its scripts, styles, icon and bundled fonts, compiled straight
//! into the binary so `rexy serve` needs no build step or files beside it.
const CSS: &str = "text/css; charset=utf-8";
const JS: &str = "text/javascript; charset=utf-8";
const TXT: &str = "text/plain; charset=utf-8";

pub fn get(path: &str) -> Option<(&'static str, &'static [u8])> {
    Some(match path {
        "/" | "/index.html" => ("text/html; charset=utf-8", include_bytes!("../../web/index.html")),
        "/manifest.webmanifest" => {
            ("application/manifest+json", include_bytes!("../../web/manifest.webmanifest"))
        }
        "/sw.js" => (JS, include_bytes!("../../web/sw.js")),
        "/icon.svg" => ("image/svg+xml", include_bytes!("../../assets/dev.rexy.client.svg")),
        "/fonts/Inter.ttf" => ("font/ttf", include_bytes!("../../assets/fonts/Inter.ttf")),
        "/fonts/JetBrainsMono.ttf" => {
            ("font/ttf", include_bytes!("../../assets/fonts/JetBrainsMono.ttf"))
        }
        "/fonts/JetBrainsMono-Italic.ttf" => {
            ("font/ttf", include_bytes!("../../assets/fonts/JetBrainsMono-Italic.ttf"))
        }
        "/fonts/Inter-LICENSE.txt" => (TXT, include_bytes!("../../assets/fonts/Inter-LICENSE.txt")),
        "/fonts/JetBrainsMono-LICENSE.txt" => {
            (TXT, include_bytes!("../../assets/fonts/JetBrainsMono-LICENSE.txt"))
        }
        "/styles/base.css" => (CSS, include_bytes!("../../web/styles/base.css")),
        "/styles/layout.css" => (CSS, include_bytes!("../../web/styles/layout.css")),
        "/styles/deck.css" => (CSS, include_bytes!("../../web/styles/deck.css")),
        "/styles/overlays.css" => (CSS, include_bytes!("../../web/styles/overlays.css")),
        "/src/posture.js" => (JS, include_bytes!("../../web/src/posture.js")),
        "/src/store.js" => (JS, include_bytes!("../../web/src/store.js")),
        "/src/transport.js" => (JS, include_bytes!("../../web/src/transport.js")),
        "/src/app.js" => (JS, include_bytes!("../../web/src/app.js")),
        "/src/box-drawing.js" => (JS, include_bytes!("../../web/src/box-drawing.js")),
        "/src/terminal-canvas.js" => (JS, include_bytes!("../../web/src/terminal-canvas.js")),
        "/src/input-ime.js" => (JS, include_bytes!("../../web/src/input-ime.js")),
        "/src/command-deck.js" => (JS, include_bytes!("../../web/src/command-deck.js")),
        "/src/overlays.js" => (JS, include_bytes!("../../web/src/overlays.js")),
        "/src/network.js" => (JS, include_bytes!("../../web/src/network.js")),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::get;

    #[test]
    fn embedded_assets_cover_the_shell_fonts_and_licenses() {
        for path in [
            "/",
            "/index.html",
            "/manifest.webmanifest",
            "/sw.js",
            "/icon.svg",
            "/fonts/Inter.ttf",
            "/fonts/JetBrainsMono.ttf",
            "/fonts/JetBrainsMono-Italic.ttf",
            "/fonts/Inter-LICENSE.txt",
            "/fonts/JetBrainsMono-LICENSE.txt",
            "/styles/base.css",
            "/styles/layout.css",
            "/styles/deck.css",
            "/styles/overlays.css",
            "/src/posture.js",
            "/src/store.js",
            "/src/transport.js",
            "/src/app.js",
            "/src/box-drawing.js",
            "/src/terminal-canvas.js",
            "/src/input-ime.js",
            "/src/command-deck.js",
            "/src/overlays.js",
            "/src/network.js",
        ] {
            let (kind, bytes) = get(path).unwrap_or_else(|| panic!("missing {path}"));
            assert!(!kind.is_empty() && !bytes.is_empty(), "empty asset {path}");
        }
        assert!(get("/icons/claude.svg").is_none());
    }
}
