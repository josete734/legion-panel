use std::{env, fs, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=resources");
    println!("cargo:rerun-if-env-changed=WINDRES");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    for name in [
        "legion-panel",
        "practicar",
        "escritorio",
        "laboratorio",
        "bandeja",
    ] {
        let dir = out.join(name);
        fs::create_dir_all(&dir).unwrap();
        let mut rc = fs::read_to_string("resources/panel.rc").unwrap();
        let mut manifest = fs::read_to_string("resources/panel.manifest").unwrap();
        if name != "legion-panel" {
            let (identity, description) = match name {
                "practicar" => ("LegionPractice", "Legion Panel - Practicar"),
                "escritorio" => ("LegionDesktop", "Legion Panel - Escritorio"),
                "laboratorio" => ("LegionLab", "Legion Panel - Laboratorio"),
                "bandeja" => ("LegionTrayLab", "Legion Panel - Bandeja"),
                _ => unreachable!(),
            };
            rc = rc
                .replace("legion-panel", name)
                .replace("Legion Panel", description);
            manifest = manifest
                .replace("LegionPanel", identity)
                .replace("Legion Panel", description);
        }
        fs::write(dir.join("panel.rc"), rc).unwrap();
        fs::write(dir.join("panel.manifest"), manifest).unwrap();
        compile_resources(name, &dir);
    }
}

fn compile_resources(name: &str, out: &std::path::Path) {
    fs::write(out.join("panel.ico"), icon(name == "practicar")).unwrap();
    let msvc = env::var("CARGO_CFG_TARGET_ENV").unwrap() == "msvc";
    let file = if msvc { "panel.res" } else { "panel.o" };
    let mut rc = if msvc {
        let mut c = Command::new("rc.exe");
        c.args(["/nologo", "/fopanel.res", "panel.rc"]);
        println!("cargo:rustc-link-arg-bin={name}=/MANIFEST:NO");
        c
    } else {
        let mut c =
            Command::new(env::var_os("WINDRES").unwrap_or("x86_64-w64-mingw32-windres".into()));
        c.args(["-i", "panel.rc", "-O", "coff", "-o", file]);
        c
    };
    assert!(
        rc.current_dir(out)
            .status()
            .expect("Windows resource compiler")
            .success()
    );
    println!(
        "cargo:rustc-link-arg-bin={name}={}",
        out.join(file).display()
    );
}

// Multi-resolution BGRA icon with a directional pad and a pair of buttons.
fn icon(practice: bool) -> Vec<u8> {
    let sizes = [16u32, 32, 48, 64, 128];
    let mut header = vec![0, 0, 1, 0, sizes.len() as u8, 0];
    let mut data = vec![];
    for n in sizes {
        let mask = n.div_ceil(32) * 4 * n;
        let size = 40 + 4 * n * n + mask;
        let offset = 6 + sizes.len() as u32 * 16 + data.len() as u32;
        header.extend([n as u8, n as u8, 0, 0, 1, 0, 32, 0]);
        header.extend(size.to_le_bytes());
        header.extend(offset.to_le_bytes());
        for v in [40, n, 2 * n, 0x200001, 0, 4 * n * n, 0, 0, 0, 0] {
            data.extend(v.to_le_bytes())
        }
        for row in (0..n).rev() {
            for col in 0..n {
                let x = (col as f32 + 0.5) / n as f32;
                let y = (row as f32 + 0.5) / n as f32;
                let a = ((x - 0.5).abs() - 0.25).max(0.);
                let b = ((y - 0.5).abs() - 0.25).max(0.);
                let alpha = ((0.23 - a.hypot(b)) * n as f32 + 0.5).clamp(0., 1.);
                let u = (x - 0.31).abs();
                let v = (y - 0.5).abs();
                let rgb = if u.min(v) < 0.048 && u.max(v) < 0.155 {
                    [248, 247, 226]
                } else if (x - 0.63).hypot(y - 0.57) < 0.069 {
                    [170, 245, 162]
                } else if (x - 0.76).hypot(y - 0.42) < 0.069 {
                    [251, 215, 120]
                } else if practice {
                    [
                        (61. - 29. * y) as u8,
                        (155. - 72. * y) as u8,
                        (23. - 14. * y) as u8,
                    ]
                } else {
                    [
                        (130. - 80. * y) as u8,
                        (80. - 58. * y) as u8,
                        (41. - 34. * y) as u8,
                    ]
                };
                data.extend(rgb);
                data.push((alpha * 255.) as u8);
            }
        }
        data.resize(data.len() + mask as usize, 0);
    }
    header.extend(data);
    header
}
