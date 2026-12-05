//! Command-line parsing.

use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl fmt::Display for Rgb {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{:02x}{:02x}{:02x}", self.r, self.g, self.b)
    }
}

/// One plotted control-change lane (a CC number on one channel).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plot {
    pub cc: u8,
    pub channel: u8,
    pub color: Rgb,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Options {
    pub plots: Vec<Plot>,
    pub port: String,
    /// Echo every incoming message to stdout.
    pub verbose: bool,
}

pub const DEFAULT_PORT: &str = "octaglide";

/// Colours assigned to plots that do not specify `--color`, in order.
///
/// Deliberately green-free: green is reserved for the real-event dots, so a
/// green plot would make its own markers invisible.
pub const PALETTE: [Rgb; 8] = [
    Rgb { r: 0xff, g: 0x88, b: 0x00 }, // orange
    Rgb { r: 0x44, g: 0xcc, b: 0xff }, // sky blue
    Rgb { r: 0xff, g: 0x44, b: 0xcc }, // magenta
    Rgb { r: 0xff, g: 0xff, b: 0x44 }, // yellow
    Rgb { r: 0xcc, g: 0x88, b: 0xff }, // violet
    Rgb { r: 0xff, g: 0x66, b: 0x33 }, // vermilion
    Rgb { r: 0x55, g: 0xaa, b: 0xff }, // blue
    Rgb { r: 0xff, g: 0xaa, b: 0xaa }, // rose
];

#[derive(Debug, PartialEq, Eq)]
pub struct UsageError(pub String);

impl fmt::Display for UsageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Parses arguments, excluding the program name.
///
/// Each `--cc` starts a new plot. A following `--channel` or `--color` applies
/// to the most recently declared plot.
pub fn parse<I>(args: I) -> Result<Options, UsageError>
where
    I: IntoIterator<Item = String>,
{
    let mut plots: Vec<Plot> = Vec::new();
    let mut port = DEFAULT_PORT.to_owned();
    let mut verbose = true;

    let mut args = args.into_iter();
    while let Some(flag) = args.next() {
        let mut value = |name: &str| {
            args.next()
                .ok_or_else(|| UsageError(format!("{name} needs a value")))
        };
        match flag.as_str() {
            "--cc" => {
                let cc = parse_u8(&value("--cc")?, "--cc", 127)?;
                let color = PALETTE[plots.len() % PALETTE.len()];
                plots.push(Plot { cc, channel: 0, color });
            }
            "--channel" => {
                let plot = plots
                    .last_mut()
                    .ok_or_else(|| UsageError("--channel must follow a --cc".into()))?;
                let raw = parse_u8(&value("--channel")?, "--channel", 16)?;
                if raw == 0 {
                    return Err(UsageError("--channel is 1-16".into()));
                }
                plot.channel = raw - 1;
            }
            "--color" => {
                let plot = plots
                    .last_mut()
                    .ok_or_else(|| UsageError("--color must follow a --cc".into()))?;
                plot.color = parse_color(&value("--color")?)?;
            }
            "--port" => port = value("--port")?,
            "--quiet" => verbose = false,
            "--help" | "-h" => return Err(UsageError(HELP.into())),
            other => {
                return Err(UsageError(format!(
                    "unknown argument '{other}' (try --help)"
                )))
            }
        }
    }

    if plots.is_empty() {
        return Err(UsageError(
            "at least one --cc is required; try --help".into(),
        ));
    }

    Ok(Options {
        plots,
        port,
        verbose,
    })
}

pub const HELP: &str = "\
midi-scope - rolling MIDI monitor

USAGE:
    midi-scope --cc <NUMBER> [--channel <1-16>] [--color <RRGGBB>] [--cc ...] [--port <NAME>]

Each --cc starts a new plot in its own row. --channel and --color apply to the
most recently declared --cc. Colours cycle a built-in palette when omitted.

OPTIONS:
    --cc <NUMBER>      Control-change number to plot (0-127); repeatable
    --channel <1-16>   MIDI channel for the preceding --cc (default 1)
    --color <RRGGBB>   Line colour for the preceding --cc, hex, no '#'
    --port <NAME>      MIDI input port to attach to (default octaglide)
    --quiet            Do not echo incoming messages to the terminal
    -h, --help         Show this help
";

fn parse_u8(raw: &str, name: &str, max: u8) -> Result<u8, UsageError> {
    let value: u8 = raw
        .parse()
        .map_err(|_| UsageError(format!("{name} must be a number, got '{raw}'")))?;
    if value > max {
        return Err(UsageError(format!("{name} must be 0-{max}, got {value}")));
    }
    Ok(value)
}

fn parse_color(raw: &str) -> Result<Rgb, UsageError> {
    let hex = raw.strip_prefix('#').unwrap_or(raw);
    if hex.len() != 6 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(UsageError(format!(
            "--color must be six hex digits (RRGGBB), got '{raw}'"
        )));
    }
    let byte = |range: std::ops::Range<usize>| {
        u8::from_str_radix(&hex[range], 16).expect("validated hex digits")
    };
    Ok(Rgb {
        r: byte(0..2),
        g: byte(2..4),
        b: byte(4..6),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(raw: &[&str]) -> Vec<String> {
        raw.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn parses_one_cc_with_channel_and_color() {
        let options = parse(args(&[
            "--cc", "3", "--channel", "1", "--color", "ff8800",
        ]))
        .unwrap();
        assert_eq!(
            options.plots,
            vec![Plot { cc: 3, channel: 0, color: Rgb { r: 0xff, g: 0x88, b: 0x00 } }]
        );
        assert_eq!(options.port, DEFAULT_PORT);
        assert!(options.verbose);
    }

    #[test]
    fn parses_multiple_cc_pairs() {
        let options = parse(args(&[
            "--cc", "3", "--channel", "1",
            "--cc", "4", "--channel", "2",
            "--cc", "5",
        ]))
        .unwrap();
        assert_eq!(options.plots.len(), 3);
        assert_eq!(options.plots[0].cc, 3);
        assert_eq!(options.plots[0].channel, 0);
        assert_eq!(options.plots[1].cc, 4);
        assert_eq!(options.plots[1].channel, 1);
        assert_eq!(options.plots[2].cc, 5);
        assert_eq!(options.plots[2].channel, 0, "channel defaults to 1");
    }

    #[test]
    fn colours_cycle_the_palette() {
        let options = parse(args(&["--cc", "1", "--cc", "2", "--cc", "3"])).unwrap();
        assert_eq!(options.plots[0].color, PALETTE[0]);
        assert_eq!(options.plots[1].color, PALETTE[1]);
        assert_eq!(options.plots[2].color, PALETTE[2]);
    }

    #[test]
    fn quiet_disables_terminal_logging() {
        let options = parse(args(&["--cc", "3", "--quiet"])).unwrap();
        assert!(!options.verbose);
    }

    #[test]
    fn channel_is_one_based_on_the_command_line() {
        let options = parse(args(&["--cc", "1", "--channel", "16"])).unwrap();
        assert_eq!(options.plots[0].channel, 15);
    }

    #[test]
    fn accepts_color_with_leading_hash() {
        let options = parse(args(&["--cc", "3", "--color", "#00ff00"])).unwrap();
        assert_eq!(options.plots[0].color, Rgb { r: 0, g: 0xff, b: 0 });
    }

    #[test]
    fn rejects_missing_cc() {
        assert!(parse(args(&[])).is_err());
    }

    #[test]
    fn rejects_channel_or_color_before_any_cc() {
        assert!(parse(args(&["--channel", "2", "--cc", "1"])).is_err());
        assert!(parse(args(&["--color", "ff0000", "--cc", "1"])).is_err());
    }

    #[test]
    fn rejects_channel_zero_and_out_of_range() {
        assert!(parse(args(&["--cc", "1", "--channel", "0"])).is_err());
        assert!(parse(args(&["--cc", "1", "--channel", "17"])).is_err());
    }

    #[test]
    fn rejects_cc_out_of_range() {
        assert!(parse(args(&["--cc", "128"])).is_err());
    }

    #[test]
    fn rejects_bad_color() {
        assert!(parse(args(&["--cc", "1", "--color", "fff"])).is_err());
        assert!(parse(args(&["--cc", "1", "--color", "gggggg"])).is_err());
    }

    #[test]
    fn rejects_unknown_flag() {
        assert!(parse(args(&["--cc", "1", "--bogus"])).is_err());
    }

    #[test]
    fn rejects_flag_without_value() {
        assert!(parse(args(&["--cc"])).is_err());
    }
}
