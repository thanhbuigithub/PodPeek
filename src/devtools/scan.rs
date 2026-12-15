use std::fs::File;
use std::io::Write;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use windows::Win32::System::SystemInformation::GetLocalTime;

use crate::pods::{Advert, Charge, Level, APPLE_COMPANY_ID};
use crate::win::ble::{Packet, Scanner};

struct Report {
    file: File,
    total: usize,
    apple: usize,
    headsets: usize,
}

/// `--scan [seconds] [file]`: writes every broadcast from nearby Apple headsets to a file, as it arrives.
pub fn run(seconds: u64, file: &std::path::Path) -> Result<(), Box<dyn std::error::Error>> {
    let report = Arc::new(Mutex::new(Report { file: File::create(file)?, total: 0, apple: 0, headsets: 0 }));

    let shared = report.clone();
    let scanner = Scanner::new(None, move |packet| {
        let mut report = shared.lock().unwrap_or_else(PoisonError::into_inner);
        report.total += 1;
        if packet.company != APPLE_COMPANY_ID {
            return;
        }
        report.apple += 1;
        if let Some(advert) = Advert::parse(&packet.data, packet.address, packet.rssi, packet.at) {
            report.headsets += 1;
            let _ = writeln!(report.file, "{}", describe(&advert, &packet));
        }
    })?;
    scanner.ensure_running();
    std::thread::sleep(Duration::from_secs(seconds));
    let state = if scanner.is_running() { "running" } else { "NOT running" };
    drop(scanner);

    let mut report = report.lock().unwrap_or_else(PoisonError::into_inner);
    let Report { total, apple, headsets, .. } = *report;
    writeln!(
        report.file,
        "\nScanned {seconds} s · watcher: {state} · {total} BLE packets with manufacturer data · {apple} from Apple · {headsets} from headsets"
    )?;
    Ok(())
}

fn describe(advert: &Advert, packet: &Packet) -> String {
    let now = unsafe { GetLocalTime() };
    let batteries = match advert.charge {
        Charge::Earbuds { left, right, case } => format!(
            "L={:<4} R={:<4} case={:<4}  charging={:<3}",
            percent(left),
            percent(right),
            percent(case),
            flags([("L", charging(left)), ("R", charging(right)), ("C", charging(case))])
        ),
        Charge::Headphones(level) => {
            format!("battery={:<4}  charging={}", percent(level), if charging(level) { "yes" } else { "no" })
        }
    };
    format!(
        "{:02}:{:02}:{:02}.{:03}  {:4} dBm  {:012X} {}  {:<24} 0x{:04X}  {batteries}  in-ear={:<2}  in-case={:<3}  \
         lid-bit={:<6}  => case-open={:<3}  raw={}",
        now.wHour,
        now.wMinute,
        now.wSecond,
        now.wMilliseconds,
        advert.rssi,
        advert.address,
        if packet.address_is_random { "random" } else { "public" },
        advert.model.name(),
        advert.model.0,
        flags([("L", advert.left_in_ear), ("R", advert.right_in_ear)]),
        if advert.any_in_case { "yes" } else { "no" },
        if advert.lid_bit_open { "open" } else { "closed" },
        if advert.case_open() { "YES" } else { "no" },
        advert.raw.iter().map(|byte| format!("{byte:02X}")).collect::<Vec<_>>().concat()
    )
}

fn percent(level: Option<Level>) -> String {
    level.map_or("—".into(), |level| format!("{}%", level.percent))
}

fn charging(level: Option<Level>) -> bool {
    level.is_some_and(|level| level.charging)
}

fn flags<const N: usize>(flags: [(&str, bool); N]) -> String {
    flags.iter().filter(|(_, on)| *on).map(|(name, _)| *name).collect()
}
