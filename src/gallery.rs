//! The offline viewer (`gallery/`) written into a pack. A page opened from a folder may load scripts but not read
//! files, so each model is written once more as a script, `viewer/<id>.js`.

use anyhow::{Context, Result, ensure};
use ok_converter_common::io::Vfs;
use ok_zero_divide_converter::pack;
use serde_json::Value;

const FILES: [(&str, &str); 5] = [
    ("index.html", include_str!("../gallery/index.html")),
    ("viewer/style.css", include_str!("../gallery/style.css")),
    ("viewer/app.js", include_str!("../gallery/app.js")),
    ("viewer/three.js", include_str!("../gallery/three/three.bundle.js")),
    ("viewer/three.LICENSE", include_str!("../gallery/three/LICENSE")),
];

pub fn write(fs: &dyn Vfs) -> Result<()> {
    ensure!(pack::is_pack(fs), "no finished pack of this game there: make it first (zd_convert pack)");
    let manifest = fs.read_string("manifest.json")?;
    let m: Value = serde_json::from_str(&manifest)?;
    fs.remove_all("viewer")?;
    let list = |v: &Value, key: &str| v.get(key).and_then(Value::as_array).cloned().unwrap_or_default();
    let fighters = list(&m, "fighters").into_iter().flat_map(|f| list(&f, "models"));
    for model in fighters.chain(list(&m, "arenas")).chain(list(&m, "models")) {
        let text = |key: &str| model.get(key).and_then(Value::as_str).context("a model without its name or file");
        let (id, data) = (text("id")?, fs.read(text("file")?)?);
        fs.write(&format!("viewer/{id}.js"), format!("ZD_LOAD(\"{id}\",\"{}\")", base64(&data)).as_bytes())?;
    }
    fs.write("viewer/manifest.js", format!("window.ZD={manifest}").as_bytes())?;
    FILES.iter().try_for_each(|(path, text)| fs.write(path, text.as_bytes()))
}

fn base64(b: &[u8]) -> String {
    let digit = |v: u32| match (v & 63) as u8 {
        v @ 0..26 => b'A' + v,
        v @ 26..52 => b'a' + v - 26,
        v @ 52..62 => b'0' + v - 52,
        62 => b'+',
        _ => b'/',
    };
    let mut out = String::with_capacity(b.len().div_ceil(3) * 4);
    for c in b.chunks(3) {
        let v = c.iter().fold(0, |v, &b| v << 8 | u32::from(b)) << (8 * (3 - c.len()));
        let digits = [v >> 18, v >> 12, v >> 6, v].map(digit).map(char::from);
        out.extend(digits.iter().take(c.len() + 1));
        out.extend(std::iter::repeat_n('=', 3 - c.len()));
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn base64_pads() {
        assert_eq!(
            ["", "f", "fo", "foo", "foob"].map(|s| super::base64(s.as_bytes())),
            ["", "Zg==", "Zm8=", "Zm9v", "Zm9vYg=="]
        );
    }
}
