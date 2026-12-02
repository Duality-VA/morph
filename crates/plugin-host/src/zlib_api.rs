//! The bounded inflate function and the Lua `zlib` namespace.
//!
//! Why this file exists: scrapers meet compressed members and want the bytes
//! after them, and decompression must stop at its caps instead of trusting the
//! stream's own limits.

use flate2::{Decompress, FlushDecompress, Status};
use mlua::{Lua, MultiValue, Value, Variadic};

use crate::api_args::{argument_error, error_result};
use crate::budget::Phase;
use crate::limits::{
    ZLIB_DEFAULT_OUT, ZLIB_DEFAULT_RATIO, ZLIB_MAX_INPUT, ZLIB_MAX_OUT, ZLIB_MAX_RATIO,
    ZLIB_RATIO_GRACE,
};
use crate::sandbox::SandboxContext;

/// The two compressed formats the namespace reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InflateFormat {
    /// RFC 1950 zlib data.
    Zlib,
    /// RFC 1951 raw deflate data.
    Raw,
}

/// The caller's caps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InflateOpts {
    /// The most output bytes allowed.
    pub max_out: u64,
    /// The most output bytes per consumed input byte, after the grace.
    pub max_ratio: u64,
}

impl Default for InflateOpts {
    fn default() -> Self {
        Self {
            max_out: ZLIB_DEFAULT_OUT,
            max_ratio: ZLIB_DEFAULT_RATIO,
        }
    }
}

/// One successful inflation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Inflated {
    /// The decompressed bytes.
    pub bytes: Vec<u8>,
    /// The input bytes the stream consumed.
    pub consumed: usize,
}

/// Which cap stopped the call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InflateLimit {
    /// The input bytes.
    Input,
    /// The output bytes.
    Output,
    /// The output-to-input ratio.
    Ratio,
}

/// Why inflation failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum InflateError {
    /// A cap was crossed.
    #[error("TooLarge: {limit:?}")]
    TooLarge {
        /// The cap.
        limit: InflateLimit,
    },
    /// The stream does not parse.
    #[error("Corrupt: {detail}")]
    Corrupt {
        /// A short reason that names no bytes.
        detail: String,
    },
}

/// Inflates one stream, never panicking and never reading past its caps.
pub fn inflate(
    format: InflateFormat,
    input: &[u8],
    opts: &InflateOpts,
) -> Result<Inflated, InflateError> {
    if input.len() as u64 > ZLIB_MAX_INPUT {
        return Err(InflateError::TooLarge {
            limit: InflateLimit::Input,
        });
    }
    let mut decompress = Decompress::new(format == InflateFormat::Zlib);
    let mut out = Vec::new();
    let mut pos = 0_usize;
    let mut buffer = [0_u8; 64 * 1024];
    loop {
        let before_in = decompress.total_in();
        let before_out = decompress.total_out();
        let status = decompress
            .decompress(&input[pos..], &mut buffer, FlushDecompress::None)
            .map_err(|_| corrupt("the compressed stream does not parse"))?;
        let consumed = (decompress.total_in() - before_in) as usize;
        let produced = (decompress.total_out() - before_out) as usize;
        pos += consumed;

        if produced > 0 {
            if out.len() as u64 + produced as u64 > opts.max_out {
                return Err(InflateError::TooLarge {
                    limit: InflateLimit::Output,
                });
            }
            out.extend_from_slice(&buffer[..produced]);
            if out.len() as u64 > ZLIB_RATIO_GRACE
                && out.len() as u64 > (pos as u64).saturating_mul(opts.max_ratio)
            {
                return Err(InflateError::TooLarge {
                    limit: InflateLimit::Ratio,
                });
            }
        }

        match status {
            Status::StreamEnd => {
                if format == InflateFormat::Zlib && !checksum_ok(&input[..pos], &out) {
                    return Err(corrupt("the stream checksum does not match"));
                }
                return Ok(Inflated {
                    bytes: out,
                    consumed: pos,
                });
            }
            Status::Ok => {
                if consumed == 0 && produced == 0 {
                    return Err(corrupt("the stream stops before its end"));
                }
            }
            Status::BufError => {
                if pos >= input.len() {
                    return Err(corrupt("the stream ends before its trailer"));
                }
            }
        }
    }
}

fn checksum_ok(consumed: &[u8], out: &[u8]) -> bool {
    if consumed.len() < 4 {
        return false;
    }
    let trailer = &consumed[consumed.len() - 4..];
    let expected = u32::from_be_bytes([trailer[0], trailer[1], trailer[2], trailer[3]]);
    adler32(out) == expected
}

fn adler32(bytes: &[u8]) -> u32 {
    let mut a = 1_u32;
    let mut b = 0_u32;
    for byte in bytes {
        a = (a + u32::from(*byte)) % 65_521;
        b = (b + a) % 65_521;
    }
    (b << 16) | a
}

fn corrupt(detail: &str) -> InflateError {
    InflateError::Corrupt {
        detail: detail.to_owned(),
    }
}

/// Installs the locked `zlib` table.
pub(crate) fn install(lua: &Lua, context: &SandboxContext) -> mlua::Result<()> {
    let zlib = lua.create_table()?;
    for (name, format) in [
        ("inflate", InflateFormat::Zlib),
        ("inflate_raw", InflateFormat::Raw),
    ] {
        let context = context.clone();
        zlib.set(
            name,
            lua.create_function(move |lua, args: Variadic<Value>| {
                call(lua, &context, name, format, args.into_iter().collect())
            })?,
        )?;
    }
    let zlib = crate::ui_api::lock(lua, &zlib, "zlib")?;
    lua.globals().set("zlib", zlib)
}

fn call(
    lua: &Lua,
    context: &SandboxContext,
    name: &str,
    format: InflateFormat,
    args: Vec<Value>,
) -> mlua::Result<MultiValue> {
    if matches!(context.phase.get(), None | Some(Phase::Load)) {
        return error_result(lua, "NotAvailable", format!("zlib.{name}: NotAvailable"));
    }
    let input = match args.first() {
        Some(Value::String(value)) => value.as_bytes(),
        _ => {
            return Err(argument_error(format!(
                "zlib.{name}: argument 1 must be a string"
            )));
        }
    };
    let opts = options(&args, name)?;
    match inflate(format, &input, &opts) {
        Ok(inflated) => {
            let mut values = MultiValue::new();
            values.push_back(Value::String(lua.create_string(&inflated.bytes)?));
            values.push_back(Value::Integer(inflated.consumed as i64));
            Ok(values)
        }
        Err(error) => {
            let (code, message) = match error {
                InflateError::TooLarge { limit } => (
                    "TooLarge",
                    format!(
                        "zlib.{name}: TooLarge ({})",
                        match limit {
                            InflateLimit::Input => format!("input limit {ZLIB_MAX_INPUT}"),
                            InflateLimit::Output => format!("output limit {}", opts.max_out),
                            InflateLimit::Ratio => format!("ratio limit {}", opts.max_ratio),
                        }
                    ),
                ),
                InflateError::Corrupt { .. } => (
                    "Corrupt",
                    format!("zlib.{name}: Corrupt (the compressed stream does not parse)"),
                ),
            };
            error_result(lua, code, message)
        }
    }
}

fn options(args: &[Value], name: &str) -> mlua::Result<InflateOpts> {
    let mut opts = InflateOpts::default();
    let table = match args.get(1) {
        None | Some(Value::Nil) => return Ok(opts),
        Some(Value::Table(table)) => table.clone(),
        _ => {
            return Err(argument_error(format!(
                "zlib.{name}: argument 2 must be a table"
            )));
        }
    };
    for pair in table.pairs::<Value, Value>() {
        let (key, value) = pair?;
        let key = match key {
            Value::String(key) => key
                .to_str()
                .map_err(|_| argument_error(format!("zlib.{name}: option names must be UTF-8")))?
                .to_owned(),
            other => {
                return Err(argument_error(format!(
                    "zlib.{name}: option names must be strings, got {}",
                    other.type_name()
                )));
            }
        };
        let number = match value {
            Value::Integer(value) => value,
            other => {
                return Err(argument_error(format!(
                    "zlib.{name}: option `{key}` must be an integer, got {}",
                    other.type_name()
                )));
            }
        };
        match key.as_str() {
            "max_out" => {
                if !(1..=ZLIB_MAX_OUT as i64).contains(&number) {
                    return Err(argument_error(format!(
                        "zlib.{name}: option `max_out` must be 1 to {ZLIB_MAX_OUT}, got {number}"
                    )));
                }
                opts.max_out = number as u64;
            }
            "max_ratio" => {
                if !(1..=ZLIB_MAX_RATIO as i64).contains(&number) {
                    return Err(argument_error(format!(
                        "zlib.{name}: option `max_ratio` must be 1 to {ZLIB_MAX_RATIO}, got {number}"
                    )));
                }
                opts.max_ratio = number as u64;
            }
            other => {
                return Err(argument_error(format!(
                    "zlib.{name}: unknown option `{other}`"
                )));
            }
        }
    }
    Ok(opts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::Compression;
    use flate2::write::{DeflateEncoder, ZlibEncoder};
    use std::io::Write;

    fn zlib(data: &[u8]) -> Vec<u8> {
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::fast());
        encoder.write_all(data).expect("write");
        encoder.finish().expect("finish")
    }

    fn raw(data: &[u8]) -> Vec<u8> {
        let mut encoder = DeflateEncoder::new(Vec::new(), Compression::fast());
        encoder.write_all(data).expect("write");
        encoder.finish().expect("finish")
    }

    fn opts(max_out: u64, max_ratio: u64) -> InflateOpts {
        InflateOpts { max_out, max_ratio }
    }

    #[test]
    fn a_zlib_stream_round_trips_and_reports_its_consumed_bytes() {
        let data = b"hello, compressed world";
        let stream = zlib(data);
        let mut padded = stream.clone();
        padded.extend_from_slice(b"trailing bytes");
        let inflated = inflate(InflateFormat::Zlib, &padded, &opts(1_000, 200)).expect("inflate");
        assert_eq!(inflated.bytes, data);
        assert_eq!(inflated.consumed, stream.len());
    }

    #[test]
    fn a_raw_deflate_stream_round_trips() {
        let data = b"raw deflate";
        let inflated = inflate(InflateFormat::Raw, &raw(data), &opts(1_000, 200)).expect("inflate");
        assert_eq!(inflated.bytes, data);
    }

    #[test]
    fn a_bad_header_a_flipped_checksum_and_a_truncated_stream_are_corrupt() {
        assert!(matches!(
            inflate(InflateFormat::Zlib, b"not zlib", &opts(1_000, 200)),
            Err(InflateError::Corrupt { .. })
        ));
        let stream = zlib(b"checksum");
        let mut flipped = stream.clone();
        let last = flipped.len() - 1;
        flipped[last] ^= 0xFF;
        assert!(matches!(
            inflate(InflateFormat::Zlib, &flipped, &opts(1_000, 200)),
            Err(InflateError::Corrupt { .. })
        ));
        let stream = zlib(b"truncated");
        assert!(matches!(
            inflate(
                InflateFormat::Zlib,
                &stream[..stream.len() / 2],
                &opts(1_000, 200)
            ),
            Err(InflateError::Corrupt { .. })
        ));
    }

    #[test]
    fn the_input_output_and_ratio_caps_are_typed() {
        let input = vec![0_u8; ZLIB_MAX_INPUT as usize + 1];
        assert!(matches!(
            inflate(InflateFormat::Raw, &input, &opts(1_000, 200)),
            Err(InflateError::TooLarge {
                limit: InflateLimit::Input
            })
        ));
        let stream = zlib(&vec![b'a'; 10_000]);
        assert!(matches!(
            inflate(InflateFormat::Zlib, &stream, &opts(100, 1_032)),
            Err(InflateError::TooLarge {
                limit: InflateLimit::Output
            })
        ));
        let stream = zlib(&vec![0_u8; 2 * 1024 * 1024]);
        assert!(matches!(
            inflate(InflateFormat::Zlib, &stream, &opts(ZLIB_MAX_OUT, 2)),
            Err(InflateError::TooLarge {
                limit: InflateLimit::Ratio
            })
        ));
    }

    proptest::proptest! {
        #![proptest_config(proptest::prelude::ProptestConfig::with_cases(64))]

        /// Property 33: Inflate is total and respects its caps.
        #[test]
        fn inflate_is_total_and_respects_its_caps(
            data in proptest::collection::vec(proptest::prelude::any::<u8>(), 0..2048),
            max_out in 0_u64..4096,
            max_ratio in 1_u64..=ZLIB_MAX_RATIO,
            cut in 0_usize..2048,
        ) {
            let stream = zlib(&data);
            let cut = cut.min(stream.len());
            let outcome = inflate(InflateFormat::Zlib, &stream[..cut], &opts(max_out.max(1), max_ratio));
            if let Ok(inflated) = &outcome {
                proptest::prop_assert!(inflated.bytes.len() as u64 <= max_out.max(1));
            }
            let _ = inflate(InflateFormat::Zlib, &data, &opts(max_out.max(1), max_ratio));
        }

        /// Property 34: Inflate round-trips an independent encoder.
        #[test]
        fn inflate_round_trips_an_independent_encoder(
            data in proptest::collection::vec(proptest::prelude::any::<u8>(), 0..4096),
            trailing in proptest::collection::vec(proptest::prelude::any::<u8>(), 0..16),
        ) {
            let options = zopfli::Options {
                iteration_count: std::num::NonZeroU64::new(1).expect("one"),
                ..zopfli::Options::default()
            };
            let mut stream = Vec::new();
            zopfli::compress(options, zopfli::Format::Zlib, data.as_slice(), &mut stream)
                .expect("zopfli");
            stream.extend_from_slice(&trailing);
            let inflated = inflate(
                InflateFormat::Zlib,
                &stream,
                &opts(data.len() as u64 + 1, ZLIB_MAX_RATIO),
            )
            .expect("round trip");
            proptest::prop_assert_eq!(&inflated.bytes, &data);
            proptest::prop_assert_eq!(inflated.consumed, stream.len() - trailing.len());
        }
    }
}
