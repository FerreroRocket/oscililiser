//! Render named scenarios of the church to PNG files.
//!
//! `church_preview <out dir> <scenario>[,<scenario>...] [--size 640x360] [--quality low|medium|high]
//!  [--look new|classic] [--cam x,y,z] [--yaw deg] [--pitch deg] [--fov deg] [--time s] [--world name] [--reveal 0..1] [--repeat n]
//!  [--slow 1] [--bones 0..1] [--land shape --height h --travel s --hue turns
//!  --shock radius --amount 0..1 --bands gain --next shape --mix 0..1] [--sink 0..1]
//!  [--waves 0..2] [--wobble 0..2]`

use osc_cathedral::Model;
use osc_cathedral::model::{Module, Piece, Seg, Vertex, material};
use osc_cathedral_render::offscreen::Offscreen;
use osc_core::cathedral::*;
use osc_core::config::{CathedralLook, ShowQuality};
use osc_core::{NUM_VOICES, VoiceFrame};
use std::f32::consts::TAU;

const ALL: &str = "majesty,glacier,ember,prism,lamps,veins,skeleton,half_dissolve,crack,explode1,explode2,\
explode3,fall1,fall2,float,rings,helix,tunnel,sphere,caustics,glass,gold,ring_skin,circuit,scope,\
ribs,ruin,neon,meadow1,meadow2,dance,moon0,moon1,moon2,moon3,moon4";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let flag = |name: &str| {
        args.iter()
            .position(|a| a == name)
            .and_then(|i| args.get(i + 1))
            .cloned()
    };
    let num = |name: &str| flag(name).and_then(|v| v.parse::<f32>().ok());
    let (Some(out), Some(names)) = (args.first(), args.get(1)) else {
        eprintln!("usage: church_preview <out dir> <scenario,...|all> [options]");
        return;
    };
    let size = flag("--size").unwrap_or_else(|| "640x360".into());
    let (w, h) = size.split_once('x').expect("--size WxH");
    let (w, h): (u32, u32) = (w.parse().expect("width"), h.parse().expect("height"));
    let quality = match flag("--quality").as_deref() {
        Some("low") => ShowQuality::Low,
        Some("medium") => ShowQuality::Medium,
        _ => ShowQuality::High,
    };
    let look = match flag("--look").as_deref() {
        Some("classic") => CathedralLook::Classic,
        _ => CathedralLook::New,
    };
    let built = osc_cathedral::build();
    let model = if built.pieces.is_empty() {
        stand_in()
    } else {
        built
    };
    println!(
        "{} stones, {:?} triangles (full, simplified), {} segments",
        model.pieces.len(),
        model.triangles(),
        model.segs.len()
    );
    std::fs::create_dir_all(out).expect("output folder");
    let mut gpu = Offscreen::new(w, h, &model, quality).expect("GPU");
    gpu.renderer().set_look(look);
    println!("{}", gpu.adapter());
    if flag("--slow").is_some() {
        // Pretend the GPU can't keep up, to see the reduced resolution.
        while let Some(line) = (0..50).find_map(|_| gpu.renderer().report_frame_time(0.1, 60.0)) {
            println!("{line}");
        }
    }
    let voices = voices();
    let list = if names == "all" { ALL } else { names };
    for name in list.split(',') {
        let mut s = scenario(name);
        if let Some(c) = flag("--cam") {
            let v: Vec<f32> = c.split(',').filter_map(|x| x.parse().ok()).collect();
            s.camera.pos = [v[0], v[1], v[2]];
        }
        s.camera.yaw = num("--yaw").map_or(s.camera.yaw, f32::to_radians);
        s.camera.pitch = num("--pitch").map_or(s.camera.pitch, f32::to_radians);
        s.camera.fov_deg = num("--fov").unwrap_or(s.camera.fov_deg);
        s.time = num("--time").unwrap_or(s.time);
        s.world.reveal = num("--reveal").unwrap_or(s.world.reveal);
        if let Some(b) = num("--bones") {
            // How much of the stone skeleton has gone too.
            s.broken.zones.iter_mut().for_each(|z| z.bones = b);
        }
        if let Some(w) = flag("--world") {
            s.world.kind = World::ALL
                .into_iter()
                .find(|k| format!("{k:?}").eq_ignore_ascii_case(&w))
                .expect("world");
            s.world.next = s.world.kind;
        }
        let mut pixels = Vec::new();
        // Reactive environments: --land calm|swell|peaks|canyon|rings|vortex, with --height, --travel, --hue.
        if let Some(l) = flag("--land") {
            s.land = land(
                &l,
                num("--height").unwrap_or(1.0),
                num("--travel").unwrap_or(20.0),
                num("--hue").unwrap_or(0.0),
            );
        }
        if let Some(r) = num("--shock") {
            // One shock at this radius (0 = none).
            s.land.shocks = Default::default();
            s.land.shocks[0] = LandShock {
                radius: r,
                level: f32::from(u8::from(r > 0.0)),
                width: 8.0 + 0.08 * r,
                hue: 0.2,
            };
        }
        if let Some(k) = num("--bands") {
            // The music louder or softer: every band times this.
            s.land.bands = s.land.bands.map(|b| (b * k).min(1.0));
        }
        if let Some(n) = flag("--next") {
            // On its way to another shape.
            s.land.b = land(&n, 1.0, 0.0, 0.0).a;
            s.land.mix = num("--mix").unwrap_or(0.5);
        }
        // The meadow over the church's floor.
        s.floor.sink = num("--sink").unwrap_or(s.floor.sink);
        // The user's sliders.
        s.land.waves = num("--waves").unwrap_or(s.land.waves);
        s.land.wobble = num("--wobble").unwrap_or(s.land.wobble);
        s.land.amount = num("--amount").unwrap_or(s.land.amount);
        for i in 0..num("--repeat").map_or(1, |n| n as usize) {
            // Repeats show the steady cost (shadow maps are kept).
            let start = std::time::Instant::now();
            pixels = gpu.frame(&s, &voices);
            let mut line = format!(
                "{name} #{i}: {:.0} ms, {:?}; ",
                start.elapsed().as_secs_f32() * 1e3,
                gpu.renderer().stats()
            );
            let mut sums: Vec<(&str, f32)> = Vec::new();
            for (n, ms) in gpu.timings() {
                match sums.iter_mut().find(|x| x.0 == n) {
                    Some(x) => x.1 += ms,
                    None => sums.push((n, ms)),
                }
            }
            for (n, ms) in sums {
                line += &format!("{n} {ms:.0}  ");
            }
            println!("{line}");
        }
        let path = format!("{out}/{name}.png");
        let file = std::fs::File::create(&path).expect("create");
        let mut enc = png::Encoder::new(std::io::BufWriter::new(file), w, h);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc.write_header().expect("png");
        writer.write_image_data(&pixels).expect("png");
    }
}

fn voices() -> VoiceFrame {
    let mut v = VoiceFrame {
        valid: true,
        ..Default::default()
    };
    for k in 0..NUM_VOICES {
        v.voices[k].level = 0.8 - 0.07 * k as f32;
        v.voices[k].presence = 0.9;
        v.voices[k].onset = 0.3;
        for i in 0..v.left[k].len() {
            let t = i as f32 / 512.0 * TAU;
            let n = 3.0 + 2.5 * k as f32;
            v.left[k][i] = (t * n).sin() * 0.7 + (t * n * 3.0 + 1.0).sin() * 0.25;
            v.right[k][i] = (t * n + 0.8).sin() * 0.7 + (t * n * 2.0).cos() * 0.25;
        }
    }
    v
}

/// Theme colours: main, accent, deep, spark.
const GLACIER: [Rgb; 4] = [
    [0.03, 0.55, 1.0],
    [0.05, 1.0, 0.75],
    [0.01, 0.07, 0.65],
    [0.75, 1.0, 1.0],
];
const EMBER: [Rgb; 4] = [
    [1.0, 0.22, 0.02],
    [1.0, 0.62, 0.10],
    [0.55, 0.02, 0.005],
    [1.0, 0.9, 0.6],
];
const PRISM: [Rgb; 4] = [
    [0.55, 0.08, 1.0],
    [0.05, 0.9, 0.35],
    [0.05, 0.10, 0.9],
    [1.0, 0.8, 0.35],
];
const NEON: [Rgb; 4] = [
    [1.0, 0.03, 0.55],
    [0.0, 0.85, 1.0],
    [0.25, 0.0, 0.7],
    [1.0, 0.85, 1.0],
];

fn theme(s: &mut CathedralState, c: [Rgb; 4], lamps: f32) {
    s.colors = c;
    for (i, a) in s.alcoves.iter_mut().enumerate() {
        a.color = c[[0, 2, 0, 1, 2][i % 5]].map(|x| x * 1.1);
        a.level = lamps;
    }
    s.ambient = std::array::from_fn(|k| 0.010 + 0.022 * c[2][k] + 0.012 * c[0][k]);
}

fn pulses(s: &mut CathedralState) {
    for (i, head) in [6.0f32, 17.0, 29.0].into_iter().enumerate() {
        s.pulses[i] = Pulse {
            head,
            width: 6.0,
            level: 1.0,
            color: s.colors[i % 2],
            down: false,
            lag: 0.12,
            origin_z: -10.0,
            zones: !0,
        };
    }
}

fn land(shape: &str, height: f32, travel: f32, hue: f32) -> LandShow {
    let a = match shape {
        "calm" => LandShape::Calm,
        "swell" => LandShape::Swell,
        "peaks" => LandShape::Peaks,
        "canyon" => LandShape::Canyon,
        "rings" => LandShape::Rings,
        "vortex" => LandShape::Vortex,
        _ => panic!("--land {shape}?"),
    };
    let shock = |radius, level, width, hue| LandShock {
        radius,
        level,
        width,
        hue,
    };
    LandShow {
        waves: 1.0,
        wobble: 1.0,
        amount: 1.0,
        a,
        b: a,
        mix: 0.0,
        height,
        travel,
        hue,
        glow: 0.7,
        bands: [0.95, 0.7, 0.5, 0.8, 0.45, 0.6, 0.35, 0.55],
        shocks: [
            shock(90.0, 0.9, 14.0, 0.2),
            shock(210.0, 0.5, 26.0, -0.2),
            LandShock::default(),
            LandShock::default(),
        ],
    }
}

fn scenario(name: &str) -> CathedralState {
    let mut s = CathedralState {
        time: 12.3,
        max_rise: 100.0,
        ..Default::default()
    };
    s.camera.pitch = 0.2;
    s.keys[0] = KeyLight {
        pos: [-4.5, 16.0, -6.0],
        target: [4.5, 9.0, -36.0],
        color: [1.7, 1.15, 0.7],
        cone: 0.75,
    };
    s.keys[1] = KeyLight {
        pos: [4.0, 5.0, -60.0],
        target: [-4.0, 20.0, -48.0],
        color: [0.35, 0.5, 1.0],
        cone: 1.0,
    };
    s.world.level = 0.8;
    let whole = |z: ZoneBreak| Break {
        zones: [z; NUM_ZONES],
        epicentre: [0.0, 12.0, -30.0],
        shock: 500.0,
        drift: 31.7,
        turn: 0.4,
        ..Break::default()
    };
    let b = |out, fall, float, gather| {
        whole(ZoneBreak {
            out,
            fall,
            float,
            gather,
            bones: 0.0,
        })
    };
    theme(&mut s, GLACIER, 0.9);
    let skin = |s: &mut CathedralState, k| {
        s.skin = SkinMix {
            a: k,
            b: k,
            mix: 0.0,
            level: 1.0,
            phase: 7.3,
            hit: 0.2,
        };
        s.keys[0].color = [0.0; 3];
        s.keys[1].color = [0.0; 3];
    };
    let open = |s: &mut CathedralState, br: Break| {
        s.broken = br;
        s.world.kind = World::Nebula;
        s.world.next = World::Nebula;
        s.world.reveal = 1.0;
        s.world.level = 1.0;
        s.lines = 0.3;
        theme(s, NEON, 0.9);
    };
    match name {
        "majesty" => {
            theme(&mut s, EMBER, 0.55);
            s.colors = GLACIER;
            s.windows = 0.8;
            s.veins = 0.05;
        }
        "glacier" => {
            skin(&mut s, Skin::Caustics);
            s.veins = 0.3;
        }
        "ember" => {
            theme(&mut s, EMBER, 0.9);
            skin(&mut s, Skin::Gold);
            s.windows = 0.25;
        }
        "prism" => {
            theme(&mut s, PRISM, 0.9);
            skin(&mut s, Skin::Glass);
        }
        "lamps" => {
            theme(&mut s, NEON, 1.0);
            s.keys[0].color = [0.0; 3];
            s.keys[1].color = [0.0; 3];
        }
        "veins" => {
            pulses(&mut s);
            s.veins = 0.4;
            s.keys[0].color = [0.35, 0.3, 0.25];
            s.keys[1].color = [0.0; 3];
        }
        "skeleton" => {
            theme(&mut s, NEON, 0.6);
            s.skeleton = 1.0;
            s.lines = 0.3;
            pulses(&mut s);
            s.world.kind = World::Nebula;
            s.world.reveal = 1.0;
        }
        "half_dissolve" => {
            s.skeleton = 0.5;
            s.lines = 0.2;
        }
        "crack" => {
            theme(&mut s, EMBER, 0.6);
            s.broken.crack = 0.9;
        }
        "explode1" => open(&mut s, b(0.12, 0.0, 0.3, 0.0)),
        "explode1b" => open(&mut s, b(0.22, 0.0, 0.3, 0.0)),
        "explode2" => open(&mut s, b(0.4, 0.0, 0.5, 0.0)),
        "explode3" => open(&mut s, b(1.0, 0.0, 0.5, 0.0)),
        "fall1" => open(&mut s, b(0.0, 0.35, 0.0, 0.0)),
        "fall2" => open(&mut s, b(0.05, 0.65, 0.0, 0.0)),
        "float" => open(&mut s, b(0.0, 0.0, 1.0, 0.0)),
        "rings" | "helix" | "tunnel" | "sphere" => {
            let mut br = b(0.5, 0.0, 0.5, 1.0);
            br.formation = match name {
                "helix" => Formation::Helix,
                "tunnel" => Formation::Tunnel,
                "sphere" => Formation::Sphere,
                _ => Formation::Rings,
            };
            open(&mut s, br);
        }
        "caustics" => skin(&mut s, Skin::Caustics),
        "glass" => skin(&mut s, Skin::Glass),
        "gold" => skin(&mut s, Skin::Gold),
        "ring_skin" => skin(&mut s, Skin::Rings),
        "circuit" => skin(&mut s, Skin::Circuit),
        "scope" => skin(&mut s, Skin::Scope),
        // Panels gone, the stone skeleton standing; and half of that gone too.
        "ribs" => open(&mut s, b(0.95, 0.0, 0.5, 0.0)),
        "ruin" => {
            let mut br = b(0.95, 0.0, 0.5, 0.0);
            br.zones.iter_mut().for_each(|z| z.bones = 0.6);
            open(&mut s, br);
        }
        "neon" => {
            theme(&mut s, NEON, 0.6);
            (s.overlay, s.lines) = (1.0, 0.9);
            s.keys
                .iter_mut()
                .for_each(|k| k.color = k.color.map(|c| c * 0.25));
        }
        "meadow1" | "meadow2" => {
            let mut br = b(0.95, 0.0, 0.5, 0.0);
            br.zones.iter_mut().for_each(|z| z.bones = 0.65);
            for z in [Zone::Floor, Zone::Altar] {
                br.zones[z as usize] = ZoneBreak::default();
            }
            open(&mut s, br);
            s.world.kind = World::Aurora;
            s.world.next = World::Aurora;
            s.floor.sink = if name == "meadow1" { 0.85 } else { 1.0 };
        }
        "dance" => {
            let mut br = b(0.95, 0.0, 0.5, 0.0);
            br.zones.iter_mut().for_each(|z| z.bones = 0.9);
            br.zones[Zone::Floor as usize] = ZoneBreak::default();
            open(&mut s, br);
            (s.floor.neon, s.floor.dance, s.floor.beat) = (1.0, 1.0, 3.3);
        }
        "moon0" | "moon1" | "moon2" | "moon3" | "moon4" => {
            theme(&mut s, GLACIER, 0.5);
            let (pos, target, cone, power) =
                osc_cathedral::conductor::CALM[usize::from(name.as_bytes()[4] - b'0')];
            s.keys[0] = KeyLight {
                pos,
                target,
                cone,
                color: [1.3, 1.05, 0.85].map(|c| c * power),
            };
            s.keys[1] = KeyLight::default();
            s.windows = 0.75;
        }
        _ => panic!("no scenario {name}; there are {ALL}"),
    }
    s
}

// ---------------------------------------------------------------- a stand-in church

struct Build(Model);

impl Build {
    fn module(
        &mut self,
        tris: &[[([f32; 3], [f32; 3]); 3]],
        mat: u8,
        segs: &[Seg],
        pieces: Vec<Piece>,
    ) {
        let m = &mut self.0;
        let (first_index, first_piece) = (m.indices.len() as u32, m.pieces.len() as u32);
        let mut radius = 0.0f32;
        for (pos, n) in tris.iter().flatten() {
            radius = radius.max(pos.iter().map(|x| x * x).sum::<f32>().sqrt());
            m.indices.push(m.vertices.len() as u32);
            m.vertices.push(Vertex {
                pos: *pos,
                normal: [
                    (n[0] * 127.0) as i8,
                    (n[1] * 127.0) as i8,
                    (n[2] * 127.0) as i8,
                    0,
                ],
                flow: pos[1],
                vein: 0,
                ao: 255,
                edge: 0,
                material: mat,
                cell: 7,
            });
        }
        let first_seg = m.segs.len() as u32;
        m.segs.extend(segs);
        m.modules.push(Module {
            name: "stand-in",
            first_index,
            index_count: tris.len() as u32 * 3,
            lod_first_index: first_index,
            lod_index_count: tris.len() as u32 * 3,
            first_seg,
            seg_count: segs.len() as u32,
            first_piece,
            piece_count: pieces.len() as u32,
            radius,
            casts_shadow: true,
            role: Default::default(),
        });
        m.pieces.extend(pieces);
    }
}

/// Boxes and drums where the church will be, until it is built.
fn stand_in() -> Model {
    let mut b = Build(Model::default());
    let piece = |pos: [f32; 3], scale: [f32; 3], zone: Zone| Piece {
        pos,
        seed: (pos[0] * 12.9 + pos[1] * 78.2 + pos[2] * 37.7).sin().abs(),
        quat: [0.0, 0.0, 0.0, 1.0],
        scale,
        flow_base: pos[1],
        flow_scale: 1.0,
        zone: zone as u32,
        lamps: [0, 6, 1, 7, 2, 8, 23, 29],
    };
    let mut cube = Vec::new();
    for axis in 0..3 {
        for sign in [-1.0f32, 1.0] {
            let v = |a: f32, c: f32| {
                let mut p = [0.0; 3];
                p[axis] = sign * 0.5;
                p[(axis + 1) % 3] = a * 0.5 * sign;
                p[(axis + 2) % 3] = c * 0.5;
                let mut n = [0.0; 3];
                n[axis] = sign;
                (p, n)
            };
            cube.push([v(-1., -1.), v(1., -1.), v(1., 1.)]);
            cube.push([v(-1., -1.), v(1., 1.), v(-1., 1.)]);
        }
    }
    let mut slabs = Vec::new();
    for x in 0..13 {
        for z in 0..38 {
            let at = [x as f32 * 2.0 - 12.0, -0.1, -(z as f32) * 2.0 - 1.0];
            slabs.push(piece(at, [2.0, 0.2, 2.0], Zone::Floor));
        }
    }
    b.module(&cube, material::MARBLE, &[], slabs);
    let mut walls = Vec::new();
    for k in 0..11 {
        for h in 0..5 {
            for (x, zone) in [(-13.0, Zone::AisleL), (13.0, Zone::AisleR)] {
                let at = [x, h as f32 * 2.2 + 1.1, -(k as f32) * 7.0 - 1.5];
                walls.push(piece(at, [0.8, 2.2, 3.0], zone));
            }
            for (x, zone) in [(-7.0, Zone::NaveWallL), (7.0, Zone::NaveWallR)] {
                let at = [x, h as f32 * 3.0 + 13.5, -(k as f32) * 7.0 - 3.5];
                walls.push(piece(at, [0.8, 3.0, 4.0], zone));
            }
        }
    }
    b.module(&cube, material::STONE, &[], walls);
    let mut drum = Vec::new();
    for k in 0..16 {
        let v = |i: i32, y: f32| {
            let (s, c) = (i as f32 / 16.0 * TAU).sin_cos();
            ([c * 0.7, y, s * 0.7], [c, 0.0, s])
        };
        drum.push([v(k, -1.0), v(k, 1.0), v(k + 1, 1.0)]);
        drum.push([v(k, -1.0), v(k + 1, 1.0), v(k + 1, -1.0)]);
    }
    let edge: Vec<Seg> = (0..4)
        .map(|k| {
            let (s, c) = (k as f32 / 4.0 * TAU).sin_cos();
            Seg {
                a: [c * 0.7, -1.0, s * 0.7],
                flow_a: -1.0,
                b: [c * 0.7, 1.0, s * 0.7],
                flow_b: 1.0,
            }
        })
        .collect();
    let mut drums = Vec::new();
    for k in 0..11 {
        for h in 0..12 {
            for x in [-6.5, 6.5] {
                let at = [x, h as f32 * 2.0 + 1.0, -(k as f32) * 7.0];
                drums.push(piece(at, [1.0; 3], Zone::Piers));
            }
        }
        for j in 0..12 {
            let a = (j as f32 + 0.5) / 12.0 * TAU / 2.0;
            let at = [6.5 * a.cos(), 22.0 + 6.0 * a.sin(), -(k as f32) * 7.0];
            let mut p = piece(at, [0.6, 0.95, 0.6], Zone::NaveVault);
            p.quat = [0.0, 0.0, (a / 2.0).sin(), (a / 2.0).cos()];
            drums.push(p);
        }
    }
    b.module(&drum, material::STONE, &edge, drums);
    b.0
}
