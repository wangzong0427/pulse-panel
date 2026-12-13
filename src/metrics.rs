pub struct Sensor {
    pub temp: Option<u8>,
    pub load: Option<u8>,
    pub watts: Option<u16>,
    pub mhz: Option<u16>,
    pub history: Vec<u8>,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fps {
    pub current: u16,
    pub average: u16,
    pub low: Option<u16>,
}
pub struct Snapshot {
    pub cpu: Sensor,
    pub gpu: Sensor,
    pub memory_gb: (f32, f32),
    pub network: Option<(f64, f64)>,
    pub fps: Option<Fps>,
    pub clock: String,
    pub date: String,
}
pub trait Metrics {
    fn sample(&mut self) -> Snapshot;
}
pub struct Demo;
impl Metrics for Demo {
    fn sample(&mut self) -> Snapshot {
        Snapshot {
            cpu: Sensor {
                temp: Some(48),
                load: Some(32),
                watts: Some(65),
                mhz: Some(4850),
                history: vec![
                    12, 15, 15, 19, 17, 24, 22, 26, 42, 36, 38, 35, 50, 66, 53, 54, 36, 33, 38, 23,
                    28, 25, 31, 26, 44, 41, 54, 50, 62, 75, 64, 63, 56, 68, 46, 44, 36, 41, 35, 28,
                    34, 31, 39, 32,
                ],
            },
            gpu: Sensor {
                temp: Some(56),
                load: Some(74),
                watts: Some(218),
                mhz: Some(2670),
                history: vec![
                    25, 28, 21, 32, 30, 35, 30, 48, 49, 57, 46, 47, 33, 36, 33, 40, 32, 29, 43, 37,
                    53, 65, 68, 59, 62, 55, 60, 75, 73, 82, 78, 75, 56, 62, 53, 46, 50, 60, 51, 63,
                    67, 78, 69, 74,
                ],
            },
            memory_gb: (13.6, 32.0),
            network: Some((32_500_000., 820_000.)),
            fps: None,
            clock: "20:48".into(),
            date: "SAT   /   DEC 12".into(),
        }
    }
}
