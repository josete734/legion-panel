#[path = "resources/mark.rs"]
mod mark;

use std::{env, fs, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rustc-check-cfg=cfg(bundled_setup)");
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
        "rescate",
        "laboratorio",
        "bandeja",
        "instalar",
    ] {
        let dir = out.join(name);
        fs::create_dir_all(&dir).unwrap();
        let mut rc = fs::read_to_string("resources/panel.rc").unwrap();
        let mut manifest = fs::read_to_string("resources/panel.manifest").unwrap();
        if name != "legion-panel" {
            let (identity, description) = match name {
                "practicar" => ("LegionPractice", "Legion Panel - Practicar"),
                "escritorio" => ("LegionDesktop", "Legion Panel - Escritorio"),
                "rescate" => ("LegionRescue", "Legion Panel - Rescate"),
                "laboratorio" => ("LegionLab", "Legion Panel - Laboratorio"),
                "bandeja" => ("LegionTrayLab", "Legion Panel - Bandeja"),
                "instalar" => ("LegionSetup", "Legion Panel - Instalar"),
                _ => unreachable!(),
            };
            rc = rc
                .replace("legion-panel", name)
                .replace("Legion Panel", description);
            manifest = manifest
                .replace("LegionPanel", identity)
                .replace("Legion Panel", description);
        }
        if name == "instalar" {
            manifest = manifest.replace(
                "</assembly>",
                r#"  <dependency>
    <dependentAssembly>
      <assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0"
        processorArchitecture="amd64" publicKeyToken="6595b64144ccf1df" language="*"/>
    </dependentAssembly>
  </dependency>
</assembly>"#,
            );
        }
        fs::write(dir.join("panel.rc"), rc).unwrap();
        fs::write(dir.join("panel.manifest"), manifest).unwrap();
        compile_resources(name, &dir);
    }
}

fn compile_resources(name: &str, out: &std::path::Path) {
    fs::write(out.join("panel.ico"), icon(name)).unwrap();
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

// Multi-resolution DIBs for Explorer, title bars, the taskbar and tray.
fn icon(name: &str) -> Vec<u8> {
    let sizes = [16u32, 20, 24, 32, 40, 48, 64, 96, 128, 256];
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
        let mut transparent = vec![0u8; mask as usize];
        for row in (0..n).rev() {
            for col in 0..n {
                let pixel = mark::pixel(name, n, col, row);
                if pixel[3] == 0 {
                    let byte = (n - 1 - row) * n.div_ceil(32) * 4 + col / 8;
                    transparent[byte as usize] |= 0x80 >> (col % 8);
                }
                data.extend(pixel);
            }
        }
        data.extend(transparent);
    }
    header.extend(data);
    header
}
