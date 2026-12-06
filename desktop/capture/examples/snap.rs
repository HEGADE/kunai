//! Takes a real snapshot and shows what came back, for checking a backend by
//! hand: `cargo run --example snap -- X Y OUT_DIR` prints the display's size
//! and scale and every window front to back, then writes the whole still and
//! a crop of the window under (X, Y) as PNGs into OUT_DIR.

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let num = |i: usize| args.get(i).and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.);
    let point = (num(0), num(1));
    let out = std::path::PathBuf::from(args.get(2).cloned().unwrap_or_else(|| ".".into()));
    std::fs::create_dir_all(&out)?;

    println!("access: {:?}", kunai_capture::access());
    let started = std::time::Instant::now();
    let snap = kunai_capture::snapshot_at(point)?;
    let f = &snap.frame;
    let (pw, ph) = f.size_points();
    println!("frame: {}x{} px, scale {}, {pw}x{ph} pt, in {:?}", f.width, f.height, f.scale, started.elapsed());
    for t in &snap.targets {
        println!("  {:>10}  {:<16} {:<32} {:?}", t.id, t.app, t.title, t.rect);
    }
    let whole = kunai_capture::Rect { x: 0., y: 0., w: pw, h: ph };
    std::fs::write(out.join("display.png"), kunai_capture::crop_png(f, whole)?)?;
    match snap.target_at(point.0, point.1) {
        Some(t) => {
            println!("under {point:?}: {} \"{}\"", t.app, t.title);
            std::fs::write(out.join("target.png"), kunai_capture::crop_png(f, t.rect)?)?;
        }
        None => println!("under {point:?}: nothing"),
    }
    Ok(())
}
