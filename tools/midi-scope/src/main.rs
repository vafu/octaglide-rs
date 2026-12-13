//! midi-scope: rolling MIDI monitor, one row per CC/channel pair.

mod acq;
mod app;
mod cli;
mod midi;
mod trace;

use std::sync::{
    Arc,
    atomic::{AtomicU32, Ordering},
};

use ringbuf::{HeapRb, traits::Split};

use acq::{Acquisition, SAMPLE_PERIOD, Sample};
use app::{PlotState, ScopeApp};
use midi::CcFilter;

fn main() -> std::process::ExitCode {
    let options = match cli::parse(std::env::args().skip(1)) {
        Ok(options) => options,
        Err(error) => {
            eprintln!("{error}");
            return std::process::ExitCode::from(2);
        }
    };

    let verbose = options.verbose;
    let _logger = match init_logging(verbose) {
        Ok(handle) => handle,
        Err(error) => {
            eprintln!("midi-scope: could not start logger: {error}");
            return std::process::ExitCode::FAILURE;
        }
    };

    // One filter + latest-value slot + display ring per plot.
    let mut filters: Vec<CcFilter> = options
        .plots
        .iter()
        .map(|plot| CcFilter::new(plot.cc, plot.channel))
        .collect();
    let latests: Vec<acq::Latest> = options.plots.iter().map(|_| acq::latest_slot()).collect();
    let callback_latests = latests.clone();
    let rates: Vec<Arc<AtomicU32>> = options
        .plots
        .iter()
        .map(|_| Arc::new(AtomicU32::new(0)))
        .collect();
    let callback_rates = rates.clone();
    let mut display_prods = Vec::with_capacity(options.plots.len());
    let mut display_cons = Vec::with_capacity(options.plots.len());
    for _ in &options.plots {
        let (prod, cons) = HeapRb::<Sample>::new(acq::DISPLAY_CAPACITY).split();
        display_prods.push(prod);
        display_cons.push(cons);
    }

    let connection = midi::open(&options.port, move |_timestamp, bytes, _data| {
        let changes = midi::decode_control_changes(bytes);

        // Logging happens off the hot path: no lock, and the logger batches.
        if verbose {
            for message in midi::decode_messages(bytes) {
                // Control changes are logged after pairing, as 14-bit values.
                let is_cc = matches!(
                    message,
                    midi_msg::MidiMsg::ChannelVoice {
                        msg: midi_msg::ChannelVoiceMsg::ControlChange { .. },
                        ..
                    }
                );
                if !is_cc {
                    log::info!("{}", midi::describe(&message));
                }
            }
        }

        for change in &changes {
            for ((filter, latest), rate) in filters
                .iter_mut()
                .zip(&callback_latests)
                .zip(&callback_rates)
            {
                if let Some(point) = filter.classify(change) {
                    if verbose {
                        log::info!(
                            "ch {} CC {} = {:.0}/16383",
                            change.channel + 1,
                            filter.cc,
                            point.value
                        );
                    }
                    rate.fetch_add(1, Ordering::Relaxed);
                    acq::publish(latest, point);
                }
            }
        }
    });

    // Acquisition: fixed-rate sampling between the two rings, one per plot.
    for (latest, prod) in latests.into_iter().zip(display_prods) {
        std::thread::spawn(move || {
            let mut acquisition = Acquisition::new(latest, prod);
            let mut next = std::time::Instant::now();
            loop {
                acquisition.tick();
                next += SAMPLE_PERIOD;
                let sleep = next.saturating_duration_since(std::time::Instant::now());
                std::thread::sleep(sleep);
            }
        });
    }

    let (connection, port_name, open_error) = match connection {
        Ok((connection, name)) => (
            Some(connection),
            name.rsplit(':').next().unwrap_or(&name).trim().to_owned(),
            None,
        ),
        Err(error) => (None, options.port.clone(), Some(error)),
    };
    if let Some(error) = &open_error {
        eprintln!("midi-scope: {error}");
    }

    let plots: Vec<PlotState> = options
        .plots
        .iter()
        .zip(display_cons)
        .zip(rates)
        .map(|((plot, samples), rate)| PlotState::new(*plot, samples, rate))
        .collect();

    let title = describe(&options, &port_name);
    let rows = options.plots.len() as f32;

    let mut scope = ScopeApp::new(options, plots, port_name);
    if let Some(error) = open_error {
        scope = scope.with_error(error);
    }

    let native_options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([420.0, 120.0 * rows.max(1.0)])
            .with_always_on_top()
            .with_title(title),
        ..Default::default()
    };

    let result = eframe::run_native(
        "midi-scope",
        native_options,
        Box::new(move |_cc| Ok(Box::new(scope))),
    );

    // Hold the connection open for the lifetime of the window.
    drop(connection);

    match result {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("midi-scope: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}

/// Window title for the configured plots.
pub fn describe(options: &cli::Options, port_name: &str) -> String {
    let labels: Vec<String> = options
        .plots
        .iter()
        .map(|plot| format!("CC {} ch {}", plot.cc, plot.channel + 1))
        .collect();
    format!("midi-scope {} [{}]", labels.join(", "), port_name)
}

/// Prints just the message, no level or timestamp noise.
fn bare_format(
    out: &mut dyn std::io::Write,
    _now: &mut flexi_logger::DeferredNow,
    record: &log::Record<'_>,
) -> std::io::Result<()> {
    writeln!(out, "{}", record.args())
}

/// Starts a buffered stdout logger.
fn init_logging(verbose: bool) -> Result<flexi_logger::LoggerHandle, flexi_logger::FlexiLoggerError> {
    use flexi_logger::{Logger, WriteMode};

    let spec = if verbose { "info" } else { "off" };
    Logger::try_with_str(spec)?
        .log_to_stdout()
        .format(bare_format)
        .write_mode(WriteMode::BufferAndFlushWith(
            64 * 1024,
            std::time::Duration::from_millis(100),
        ))
        .start()
}
