//! The pack end to end. Without the disc: an image of zeros and a disc of another game give an error and leave the
//! output as it was. With it (`ZD_DISC`: the image, in any format the converter reads): what it holds, every file the
//! manifest names, the same bytes with one thread and with several, and its files damaged never a panic.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

use ok_converter_common::disc::Disc;
use ok_converter_common::io::{Ctx, DiscFile, Entry, ReadSeek, Vfs};
use ok_zero_divide_converter::archive::{Table, lz};
use ok_zero_divide_converter::disc::Game;
use ok_zero_divide_converter::motion::{Curves, Rig};
use ok_zero_divide_converter::skeleton::Skeleton;
use ok_zero_divide_converter::texture::{Vram, find_tims};
use ok_zero_divide_converter::tmd::{self, Part, Scene};
use ok_zero_divide_converter::{audio, gltf, pack};
use serde_json::Value;
use std::collections::BTreeMap;
use std::hash::{DefaultHasher, Hasher};
use std::path::Path;
use std::sync::Mutex;

/// A disc image in memory.
struct MemDisc(Vec<u8>);

impl DiscFile for MemDisc {
    fn name(&self) -> String {
        "mem.bin".into()
    }
    fn open(&self) -> anyhow::Result<Box<dyn ReadSeek>> {
        Ok(Box::new(std::io::Cursor::new(self.0.clone())))
    }
}

/// A pack in memory: each file's first bytes, size and hash, and the manifest whole.
#[derive(Default)]
struct Hashed(Mutex<BTreeMap<String, Written>>, Mutex<Vec<u8>>);

type Written = (Vec<u8>, usize, u64);

impl Vfs for Hashed {
    fn read(&self, path: &str) -> anyhow::Result<Vec<u8>> {
        anyhow::ensure!(path == "manifest.json" && self.exists(path), "no {path}");
        Ok(self.1.lock().unwrap().clone())
    }
    fn write(&self, path: &str, data: &[u8]) -> anyhow::Result<()> {
        let mut h = DefaultHasher::new();
        h.write(data);
        let head = data.iter().take(12).copied().collect();
        let old = self.0.lock().unwrap().insert(path.into(), (head, data.len(), h.finish()));
        assert!(old.is_none(), "{path} was written twice");
        if path == "manifest.json" {
            *self.1.lock().unwrap() = data.to_vec();
        }
        Ok(())
    }
    fn exists(&self, path: &str) -> bool {
        self.0.lock().unwrap().contains_key(path)
    }
    fn list(&self, _: &str) -> anyhow::Result<Vec<Entry>> {
        Ok(Vec::new())
    }
    fn remove_all(&self, path: &str) -> anyhow::Result<()> {
        self.0.lock().unwrap().retain(|p, _| !p.starts_with(path));
        Ok(())
    }
}

fn convert(disc: &dyn DiscFile, out: &Hashed, jobs: usize, only: &[&str]) -> anyhow::Result<Value> {
    pack::convert(&Ctx { out, log: &|_| {}, jobs }, disc, only)
}

fn put(b: &mut Vec<u8>, at: usize, data: &[u8]) {
    b.resize(b.len().max(at + data.len()), 0);
    b[at..at + data.len()].copy_from_slice(data);
}

/// A raw disc image of one file in its root folder.
fn disc(name: &str, data: &[u8]) -> Vec<u8> {
    let mut record = vec![0u8; 33 + name.len()];
    record[0] = record.len() as u8;
    record[2] = 19;
    put(&mut record, 10, &(data.len() as u32).to_le_bytes());
    record[32] = name.len() as u8;
    put(&mut record, 33, name.as_bytes());
    let mut volume = vec![0; 170];
    put(&mut volume, 1, b"CD001");
    volume[158] = 18;
    put(&mut volume, 166, &2048u32.to_le_bytes());
    let mut image = vec![0; 20 * 2352];
    for (sector, data) in [(16, &volume[..]), (18, &record), (19, data)] {
        put(&mut image, sector * 2352 + 24, data);
    }
    image
}

#[test]
fn zeros_and_another_disc_are_errors() {
    let out = Hashed::default();
    out.write("kept", b"a pack from before").unwrap();
    let zeros = [0, 1, 40].map(|sectors| vec![0; sectors * 2352]);
    for image in zeros.into_iter().chain([disc("SYSTEM.CNF;1", b"BOOT = cdrom:\\SLUS_004.02;1")]) {
        let e = convert(&MemDisc(image), &out, 1, &[]).unwrap_err();
        assert!(format!("{e:#}").contains("not Zero Divide USA (SLUS-00183)"), "{e:#}");
    }
    // the right disc with nothing else on it, and a part there is not
    let empty = MemDisc(disc("SYSTEM.CNF;1", b"BOOT = cdrom:\\SLUS_001.83;1"));
    assert!(format!("{:#}", convert(&empty, &out, 1, &[]).unwrap_err()).contains("ZERO.EXE"));
    assert!(format!("{:#}", convert(&empty, &out, 1, &["movies"]).unwrap_err()).contains("movies"));
    // nothing was removed, nothing written; and that is no pack
    assert_eq!(out.0.lock().unwrap().len(), 1);
    assert!(!pack::is_pack(&out));
}

/// The disc `ZD_DISC` names, for the tests that need it.
fn real() -> Option<Disc> {
    std::env::var_os("ZD_DISC").map(|path| Disc::open_path(Path::new(&path)).unwrap())
}

#[test]
fn the_disc() {
    let Some(disc) = real() else { return };
    let out = Hashed::default();
    let m = convert(disc.data().unwrap(), &out, 8, &[]).unwrap();
    let counts = pack::PARTS.map(|p| m[p].as_array().unwrap().len());
    assert_eq!(counts, [22, 10, 15, 216, 65, 26]);
    let files = out.0.lock().unwrap();
    let mut named = 1; // the manifest
    let mut check = |file: &Value, magic: &[u8]| {
        let (head, size, _) = &files[file.as_str().unwrap()];
        assert!(head.starts_with(magic), "{file}");
        assert!(magic != b"glTF" || head[8..12] == (*size as u32).to_le_bytes(), "{file}");
        named += 1;
    };
    let list = |v: &Value, key: &str| v[key].as_array().unwrap().clone();
    let models = list(&m, "fighters").iter().flat_map(|f| list(f, "models")).collect::<Vec<_>>();
    models.iter().chain(&list(&m, "arenas")).chain(&list(&m, "models")).for_each(|x| check(&x["file"], b"glTF"));
    list(&m, "images").iter().flat_map(|i| list(i, "files")).for_each(|f| check(&f, b"\x89PNG"));
    list(&m, "sounds").iter().chain(&list(&m, "music")).for_each(|s| check(&s["file"], b"fLaC"));
    assert_eq!(files.len(), named);
    assert_eq!((models[0]["id"].as_str(), models[0]["clips"].as_u64()), (Some("zero_1"), Some(202)));
}

#[test]
fn one_thread_writes_the_same() {
    let Some(disc) = real() else { return };
    // (without the pictures and the music, which take the longest)
    let only = ["fighters", "arenas", "models", "sounds"];
    let (one, many) = (Hashed::default(), Hashed::default());
    let m = convert(disc.data().unwrap(), &one, 1, &only).unwrap();
    assert_eq!(m, convert(disc.data().unwrap(), &many, 8, &only).unwrap());
    assert_eq!(*one.0.lock().unwrap(), *many.0.lock().unwrap());
}

/// Each reader over the disc's data cut short, and with a byte changed.
#[test]
fn damaged_files_are_no_panic() {
    let Some(disc) = real() else { return };
    let mut game = Game::open(disc.data().unwrap()).unwrap();
    let curves = Curves::parse(&game.read("ZERO.EXE").unwrap()).unwrap();
    let vram = Vram::default();
    let damage = |b: &[u8], try_it: &dyn Fn(&[u8])| {
        for k in 0..64 {
            try_it(&b[..b.len() * k / 64]);
            // (most fields are near the start)
            for at in [k, k * 9, b.len() * k / 64] {
                let mut bad = b.to_vec();
                if let Some(v) = bad.get_mut(at) {
                    *v ^= 0xff;
                }
                try_it(&bad);
            }
        }
    };
    let model = |b: &[u8]| {
        for o in tmd::parse(b).unwrap_or_default() {
            let _ = Scene::new(&vram).mesh("", &[Part::from(&o)], &[]);
        }
    };
    let fighter = game.read("UNIT/XTAL1.DAT").unwrap();
    let s = Table::parse(&fighter).unwrap();
    damage(s.get(8).unwrap(), &model);
    damage(s.get(16).unwrap(), &|b| drop(find_tims(b, "")));
    let rig = |bones: &[u8]| {
        let [a, b, c] = [bones, s.get(5).unwrap(), s.get(6).unwrap()].map(Skeleton::parse);
        Some(Rig { skeletons: [a.ok()?, b.ok()?, c.ok()?], curves: &curves })
    };
    let bank = s.get(3).unwrap();
    let first = u32::from_le_bytes(bank[8..12].try_into().unwrap()) as usize;
    let motion = lz(&bank[first..]).unwrap();
    let good = rig(s.get(4).unwrap()).unwrap();
    damage(&motion, &|b| drop(good.poses(b)));
    damage(s.get(4).unwrap(), &|b| drop(rig(b).map(|r| r.poses(&motion))));
    damage(&bank[..first + 4096], &|b| drop(good.animate(&mut gltf::Glb::default(), b, 0)));
    let sounds = game.read("SYS/DJ2000.DAT").unwrap();
    let s = Table::parse(&sounds).unwrap();
    damage(s.get(2).unwrap(), &|b| drop(audio::vab(b, s.get(3).unwrap())));
}
