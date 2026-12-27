//! `t1_convert DISC [OUTDIR] [characters,stages,media]` (convert_all: the viewer's files), or `t1_convert MODULE
//! ARGS...` for one of the modules: export_characters, export_stages, export_media.

use ok_tekken1_converter::{convert_all, export_characters, export_media, export_stages};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let rest = args.get(1..).unwrap_or(&[]);
    let r = match args.first().map(String::as_str) {
        Some("export_characters") => export_characters::main(rest),
        Some("export_stages") => export_stages::main(rest),
        Some("export_media") => export_media::main(rest),
        _ => convert_all::main(&args),
    };
    if let Err(e) = r {
        eprintln!("error: {e:#}");
        std::process::exit(1);
    }
}
