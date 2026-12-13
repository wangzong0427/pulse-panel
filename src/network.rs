use std::{collections::HashMap, time::Instant};
use windows_sys::Win32::NetworkManagement::{IpHelper::*, Ndis::IfOperStatusUp};

type Counters = HashMap<u64, (u64, u64)>;

fn counters() -> Option<Counters> {
    let mut table = std::ptr::null_mut();
    unsafe {
        if GetIfTable2(&mut table) != 0 {
            return None;
        }
        let rows = std::slice::from_raw_parts(
            std::ptr::addr_of!((*table).Table).cast::<MIB_IF_ROW2>(),
            (*table).NumEntries as usize,
        );
        let mut values = Counters::new();
        for row in rows {
            // HardwareInterface is bit zero. Avoid counting VPN and loopback traffic twice.
            if row.OperStatus == IfOperStatusUp
                && row.InterfaceAndOperStatusFlags._bitfield & 1 != 0
            {
                values.insert(row.InterfaceLuid.Value, (row.InOctets, row.OutOctets));
            }
        }
        FreeMibTable(table.cast());
        Some(values)
    }
}
#[derive(Default)]
pub struct Network(Option<(Instant, Counters)>);
impl Network {
    pub fn sample(&mut self) -> Option<(f64, f64)> {
        let latest = counters();
        self.update(Instant::now(), latest)
    }
    fn update(&mut self, now: Instant, latest: Option<Counters>) -> Option<(f64, f64)> {
        let previous = self.0.take();
        self.0 = latest.map(|c| (now, c));
        let (then, old) = previous?;
        let seconds = now.duration_since(then).as_secs_f64();
        if seconds == 0. || seconds > 4. {
            return None;
        }
        let mut rates = (0., 0.);
        for (id, (rx, tx)) in &self.0.as_ref()?.1 {
            if let Some((r, t)) = old.get(id) {
                rates.0 += rx.saturating_sub(*r) as f64 / seconds;
                rates.1 += tx.saturating_sub(*t) as f64 / seconds;
            }
        }
        Some(rates)
    }
}
#[test]
fn deltas_ignore_resets_new_adapters_and_pauses() {
    use std::time::Duration;
    let now = Instant::now();
    let mut n = Network::default();
    let mut step = |s, c| n.update(now + Duration::from_secs(s), Some(c));
    assert_eq!(
        step(0, HashMap::from([(1, (10, 80)), (2, (100, 100))])),
        None
    );
    assert_eq!(
        step(
            2,
            HashMap::from([(1, (30, 20)), (2, (110, 140)), (3, (9999, 9999))])
        ),
        Some((15., 20.))
    );
    assert_eq!(step(9, HashMap::new()), None);
}
