//! Sends MIDI Start plus a 24-PPQN clock at a chosen BPM, for e2e checks.
//!
//! cargo run --manifest-path tests/host/Cargo.toml --example clock_sender -- 90 5

#[cfg(feature = "host")]
mod host {
    use std::{thread, time::Duration};

    pub fn run() {
        let args: Vec<String> = std::env::args().skip(1).collect();
        let bpm: f64 = args.first().and_then(|v| v.parse().ok()).unwrap_or(120.0);
        let seconds: f64 = args.get(1).and_then(|v| v.parse().ok()).unwrap_or(5.0);
        let period = Duration::from_secs_f64(60.0 / bpm / 24.0);

        let output = midir::MidiOutput::new("clock-sender").expect("midi output");
        let port = output
            .ports()
            .into_iter()
            .find(|port| {
                output
                    .port_name(port)
                    .map(|name| name.contains("octaglide-in"))
                    .unwrap_or(false)
            })
            .expect("octaglide-in port");
        let mut connection = output.connect(&port, "clock").expect("connect");

        connection.send(&[0xFA]).expect("start");
        let ticks = (seconds / period.as_secs_f64()) as usize;
        for _ in 0..ticks {
            thread::sleep(period);
            connection.send(&[0xF8]).expect("clock");
        }
        connection.send(&[0xFC]).ok();
    }
}

#[cfg(feature = "host")]
fn main() {
    host::run();
}

#[cfg(not(feature = "host"))]
fn main() {
    panic!("clock_sender requires the host feature");
}
