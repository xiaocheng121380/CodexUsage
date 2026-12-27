use base64::{Engine, engine::general_purpose::STANDARD};
use sha2::{Digest, Sha256};
use std::{fs, path::Path};

fn read(name: &str) -> String {
    fs::read_to_string(Path::new("ui").join(name))
        .unwrap()
        .replace("\r\n", "\n")
}

pub fn build(out: &Path) {
    let hash = |s: &str| STANDARD.encode(Sha256::digest(s.as_bytes()));
    let css = read("styles.css");
    let js = read("app.js");
    let html = read("index.html")
        .replace("@CSS_HASH@", &hash(&css))
        .replace("@JS_HASH@", &hash(&js))
        .replace("@CSS@", &css)
        .replace("@JS@", &js);
    assert!(html.encode_utf16().count() < 1_000_000);
    fs::write(out.join("index.html"), html).unwrap();
    fs::write(out.join("app.ico"), icon()).unwrap();
}

// Three rising columns on a rounded blue tile, rendered at each Windows icon size.
fn icon() -> Vec<u8> {
    let sizes = [16u32, 24, 32, 48, 64, 128];
    let mut ico = vec![0, 0, 1, 0, sizes.len() as u8, 0];
    let mut data = Vec::new();
    for n in sizes {
        let offset = 6 + sizes.len() * 16 + data.len();
        let mask = n.div_ceil(32) * 4 * n;
        let size = 40 + 4 * n * n + mask;
        ico.extend([n as u8, n as u8, 0, 0, 1, 0, 32, 0]);
        ico.extend(size.to_le_bytes());
        ico.extend((offset as u32).to_le_bytes());
        for word in [40, n, n * 2, 0x200001, 0, n * n * 4, 0, 0, 0, 0] {
            data.extend(word.to_le_bytes());
        }
        for y in 0..n {
            for x in 0..n {
                let (a, b) = (
                    (x as f32 + 0.5) * 32. / n as f32,
                    (y as f32 + 0.5) * 32. / n as f32,
                );
                let dx = (a - 16.).abs() - 8.;
                let dy = (b - 16.).abs() - 8.;
                let inside = dx.max(0.).powi(2) + dy.max(0.).powi(2) <= 64.;
                let bar = [(9., 15.), (16., 21.), (23., 26.)]
                    .iter()
                    .any(|&(cx, h)| (a - cx).powi(2) + (b - b.clamp(8., h - 2.)).powi(2) <= 5.);
                data.extend(if bar {
                    [255, 255, 255, 255]
                } else if inside {
                    [238, 91, 67, 255]
                } else {
                    [0; 4]
                });
            }
        }
        data.resize(data.len() + mask as usize, 0);
    }
    ico.extend(data);
    ico
}
