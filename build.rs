use std::{env, fs, path::PathBuf, process::Command};
// Multi-resolution 32-bit ICO with the same three bars as the header.
fn icon() -> Vec<u8> {
    let sizes = [16usize, 20, 24, 32, 40, 48, 64, 128, 256];
    let mut out = vec![0, 0, 1, 0, sizes.len() as u8, 0];
    let mut data = vec![];
    for n in sizes {
        let mask = n * n.div_ceil(32) * 4;
        let size = 40 + n * n * 4 + mask;
        out.extend([n as u8, n as u8, 0, 0, 1, 0, 32, 0]);
        out.extend((size as u32).to_le_bytes());
        out.extend(((6 + 16 * sizes.len() + data.len()) as u32).to_le_bytes());
        for v in [40, n, n * 2, 0x200001, 0, n * n * 4, 0, 0, 0, 0] {
            data.extend((v as u32).to_le_bytes());
        }
        for y in (0..n).rev() {
            for x in 0..n {
                let (mut alpha, mut ink) = (0, 0);
                for j in 0..4 {
                    for i in 0..4 {
                        let coord = |v: usize| (v as f32 + 0.5) * 8. / n as f32;
                        let (a, b) = (coord(x * 4 + i), coord(y * 4 + j));
                        let dx = (a - 16.).abs() - 8.;
                        let dy = (b - 16.).abs() - 8.;
                        if dx.max(0.).powi(2) + dy.max(0.).powi(2) <= 64. {
                            alpha += 1;
                        }
                        for (pos, h) in [(9., 8.), (16., 19.), (23., 13.)] {
                            if (a - pos).abs() <= 2.2 && b >= 25. - h && b <= 25. {
                                ink += 1;
                            }
                        }
                    }
                }
                for (hi, lo) in [(201, 21), (218, 18), (100, 16)] {
                    data.push(((hi * (16 - ink) + lo * ink) / 16) as u8)
                }
                data.push(((alpha * 255 + 8) / 16) as u8);
            }
        }
        data.resize(data.len() + mask, 0);
    }
    out.extend(data);
    out
}
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=RC");
    let d = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    println!("cargo:rerun-if-changed=src/CpuMonitor.cs");
    let csc = PathBuf::from(env::var_os("SystemRoot").unwrap())
        .join(r"Microsoft.NET\Framework64\v4.0.30319\csc.exe");
    let sensor = d.join("PulsePanel.Sensor.exe");
    fs::copy("src/CpuMonitor.cs", d.join("CpuMonitor.cs")).unwrap();
    assert!(
        Command::new(csc)
            .current_dir(&d)
            .args(["/nologo", "/optimize+", "/target:winexe", "/platform:x64"])
            .arg("/out:PulsePanel.Sensor.exe")
            .arg("CpuMonitor.cs")
            .stdout(std::process::Stdio::inherit())
            .status()
            .unwrap()
            .success()
    );
    fs::copy(
        &sensor,
        d.ancestors().nth(3).unwrap().join("PulsePanel.Sensor.exe"),
    )
    .unwrap();
    fs::write(d.join("pulse.ico"), icon()).unwrap();
    fs::write(d.join("pulse.rc"), "101 ICON \"pulse.ico\"\n").unwrap();
    let rc = env::var_os("RC")
        .map(PathBuf::from)
        .or_else(|| {
            let kit = PathBuf::from(env::var_os("ProgramFiles(x86)")?).join(r"Windows Kits\10\bin");
            fs::read_dir(kit)
                .ok()?
                .flatten()
                .map(|e| e.path().join(r"x64\rc.exe"))
                .filter(|p| p.is_file())
                .max()
        })
        .unwrap_or_else(|| "rc.exe".into());
    assert!(
        Command::new(rc)
            .current_dir(&d)
            .args(["/nologo", "/fo", "pulse.res", "pulse.rc"])
            .status()
            .unwrap()
            .success()
    );
    println!(
        "cargo:rustc-link-arg-bin=pulse-panel={}",
        d.join("pulse.res").display()
    );
}
