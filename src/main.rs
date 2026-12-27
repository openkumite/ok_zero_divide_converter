//! `zd_convert pack DISC PACK [PART...]`: the pack (pack.rs) of the disc image DISC (.chd, .cue/.bin, or one in an
//! archive) into the folder PACK (emptied first), all of it or the parts named.
//! `zd_convert gallery PACK`: adds the offline viewer to a pack: open its index.html.

mod gallery;

use anyhow::{Result, bail};
use ok_converter_common::disc::Disc;
use ok_converter_common::io::{Ctx, StdFs, Vfs, print_line};
use ok_zero_divide_converter::pack;
use std::path::Path;

const USAGE: &str = "usage: zd_convert pack DISC PACK [fighters|arenas|models|images|sounds|music ...]\n       \
                     zd_convert gallery PACK";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let r = match args.as_slice() {
        ["pack", disc, out, only @ ..] => pack_main(disc, out, only),
        ["gallery", pack] => gallery_main(pack),
        _ => Err(anyhow::anyhow!(USAGE)),
    };
    if let Err(e) = r {
        eprintln!("error: {e:#}");
        std::process::exit(1);
    }
}

fn pack_main(disc: &str, out: &str, only: &[&str]) -> Result<()> {
    let fs = StdFs(out.into());
    // the conversion empties the folder: only one that is empty already or holds a pack
    if !fs.list("")?.is_empty() && !pack::is_pack(&fs) {
        bail!("{out} is not empty and holds no finished pack of this game: name a new folder, or empty it yourself");
    }
    let disc = Disc::open_path(Path::new(disc))?;
    let jobs = std::thread::available_parallelism().map_or(1, |n| n.get());
    pack::convert(&Ctx { out: &fs, log: &print_line, jobs }, disc.data()?, only)?;
    Ok(())
}

fn gallery_main(out: &str) -> Result<()> {
    gallery::write(&StdFs(out.into()))?;
    print_line(&format!("open {}", Path::new(out).join("index.html").display()));
    Ok(())
}
