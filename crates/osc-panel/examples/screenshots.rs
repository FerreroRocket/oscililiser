//! Render the control panel offscreen with the mock store/host and write PNGs.
//!
//! ```text
//! WGPU_BACKEND=gl LIBGL_ALWAYS_SOFTWARE=1 EGL_PLATFORM=surfaceless \
//!   cargo run --release -p osc-panel --example screenshots [-- out_dir]
//! ```

use osc_panel::mock::{MockHost, MockStore};
use osc_panel::offscreen::Offscreen;
use osc_panel::{Panel, Tab};
use std::path::Path;
use toml::Value;

const SIZE: [u32; 2] = [900, 640];

fn panel() -> Panel {
    Panel::new(Box::new(MockStore::new()), Box::new(MockHost::default()))
}

fn save(path: &Path, rgba: &[u8]) {
    let f = std::fs::File::create(path).expect("create png");
    let mut e = png::Encoder::new(std::io::BufWriter::new(f), SIZE[0], SIZE[1]);
    e.set_color(png::ColorType::Rgba);
    e.set_depth(png::BitDepth::Eight);
    e.write_header()
        .and_then(|mut w| w.write_image_data(rgba))
        .expect("write png");
    println!("wrote {}", path.display());
}

fn main() {
    let out = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "docs/img/phase12".into());
    let out = Path::new(&out);
    std::fs::create_dir_all(out).expect("out dir");
    let mut off = Offscreen::new().expect("offscreen GPU");
    let t = Some(0.1); // cursor-blink phase: on

    // 1. Simple tab, defaults.
    let mut p = panel();
    save(
        &out.join("simple.png"),
        &off.render(&mut p, SIZE, 3, vec![], t),
    );

    // 2. Simple tab, edge mode, a lowered flash rate and a nudged feel slider.
    let mut p = panel();
    p.apply("display.mode", Value::String("edge".into()))
        .unwrap();
    p.apply("flash.max_per_second", Value::Float(2.0)).unwrap();
    p.apply("audio.sync_out.enabled", Value::Boolean(true))
        .unwrap();
    p.apply("analysis.impact.min_contrast_db", Value::Float(4.4))
        .unwrap();
    p.apply("director.palette", Value::String("prodigy".into()))
        .unwrap();
    save(
        &out.join("simple_edge.png"),
        &off.render(&mut p, SIZE, 3, vec![], t),
    );

    // 3. Advanced: analysis.impact with one overridden key and one validation error.
    let mut p = panel();
    p.tab = Tab::Advanced;
    p.section = "analysis.impact".into();
    p.commit_text("analysis.impact.min_contrast_db", "9");
    p.commit_text("analysis.impact.min_void_db", "15 dB?");
    save(
        &out.join("advanced_impact.png"),
        &off.render(&mut p, SIZE, 3, vec![], t),
    );

    // 3b. Advanced search.
    let mut p = panel();
    p.tab = Tab::Advanced;
    p.search = "delay".into();
    p.apply("display.mode", Value::String("fullscreen".into()))
        .unwrap();
    save(
        &out.join("advanced_search.png"),
        &off.render(&mut p, SIZE, 3, vec![], t),
    );

    // 4. Reset-confirm dialog.
    let mut p = panel();
    p.tab = Tab::Advanced;
    p.section = "flash".into();
    p.commit_text("flash.max_per_second", "2");
    p.commit_text("flash.strobe_enabled", "false");
    p.commit_text("director.accents.gate_percentile", "0.45");
    p.confirm_reset = true;
    save(
        &out.join("reset_confirm.png"),
        &off.render(&mut p, SIZE, 3, vec![], t),
    );

    // 4b. Turning a flash limit off: the photosensitivity confirm dialog (unticked on the Simple tab).
    let mut p = panel();
    p.apply("flash.limit_rate", Value::Boolean(false)).unwrap();
    assert_eq!(p.confirm_opt_out.as_deref(), Some("flash.limit_rate"));
    save(
        &out.join("flash_limit_confirm.png"),
        &off.render(&mut p, SIZE, 3, vec![], t),
    );

    // 4c. Simple tab with both flash limits off (confirmed): warnings and the greyed rate slider.
    let mut p = panel();
    for k in ["flash.limit_brightness", "flash.limit_rate"] {
        p.apply(k, Value::Boolean(false)).unwrap();
        p.confirm_opt_out();
    }
    save(
        &out.join("simple_limits_off.png"),
        &off.render(&mut p, SIZE, 3, vec![], t),
    );

    // 5. About.
    let mut p = panel();
    p.tab = Tab::About;
    save(
        &out.join("about.png"),
        &off.render(&mut p, SIZE, 3, vec![], t),
    );
}
