//! Prometheus text exposition format 0.0.4.

use std::fmt::{self, Write};

use crate::label::{escape_help, escape_label};
use crate::registry::{Family, SampleValue};

/// Format a float the way Prometheus expects: shortest round-trip, `+Inf`, `-Inf`, `NaN`.
pub(crate) fn format_f64(v: f64) -> String {
    if v.is_nan() {
        "NaN".to_owned()
    } else if v == f64::INFINITY {
        "+Inf".to_owned()
    } else if v == f64::NEG_INFINITY {
        "-Inf".to_owned()
    } else {
        v.to_string()
    }
}

pub(crate) fn write(families: &[Family], out: &mut impl Write) -> fmt::Result {
    let mut scratch = String::new();
    for family in families {
        scratch.clear();
        escape_help(family.help, &mut scratch);
        writeln!(out, "# HELP {} {}", family.name, scratch)?;
        writeln!(out, "# TYPE {} {}", family.name, family.kind.as_str())?;
        for sample in &family.samples {
            write!(out, "{}{}", family.name, sample.suffix)?;
            if !sample.labels.is_empty() {
                out.write_char('{')?;
                for (i, (name, value)) in sample.labels.iter().enumerate() {
                    if i > 0 {
                        out.write_char(',')?;
                    }
                    scratch.clear();
                    escape_label(value, &mut scratch);
                    write!(out, "{name}=\"{scratch}\"")?;
                }
                out.write_char('}')?;
            }
            match sample.value {
                SampleValue::U64(v) => writeln!(out, " {v}")?,
                SampleValue::I64(v) => writeln!(out, " {v}")?,
                SampleValue::F64(v) => writeln!(out, " {}", format_f64(v))?,
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn floats() {
        assert_eq!(format_f64(0.005), "0.005");
        assert_eq!(format_f64(1.0), "1");
        assert_eq!(format_f64(10.0), "10");
        assert_eq!(format_f64(f64::INFINITY), "+Inf");
        assert_eq!(format_f64(f64::NEG_INFINITY), "-Inf");
        assert_eq!(format_f64(f64::NAN), "NaN");
        assert_eq!(format_f64(0.1 + 0.2), "0.30000000000000004");
    }
}
