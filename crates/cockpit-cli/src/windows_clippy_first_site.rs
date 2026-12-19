use super::strip_ansi_csi;

#[derive(Default)]
pub(super) struct FirstClippySite {
    started: bool,
    closed: bool,
    eq_op_heading: bool,
    code: Option<DiagnosticCode>,
    location: Option<(u32, u32)>,
}

#[derive(Clone, Copy)]
enum DiagnosticCode {
    Number(u16),
    Link,
    ClippyEqOp,
}

impl FirstClippySite {
    pub(super) fn observe(&mut self, raw: &str) {
        if self.closed {
            return;
        }
        let normalized = strip_ansi_csi(raw);
        let row = normalized.trim_end();
        if row.starts_with("error: could not compile ")
            || row.starts_with("error: aborting due to ")
        {
            self.closed |= self.started;
            return;
        }
        let numbered = row.strip_prefix("error[E").and_then(|value| {
            let (number, _) = value.split_once("]:")?;
            (number.len() == 4 && number.bytes().all(|b| b.is_ascii_digit()))
                .then(|| number.parse::<u16>().ok())
                .flatten()
        });
        if numbered.is_some() || row.starts_with("error: ") {
            if self.started {
                self.closed = true;
                return;
            }
            self.started = true;
            self.eq_op_heading = row
                .strip_prefix("error: equal expressions as operands to `")
                .and_then(|rest| rest.strip_suffix('`'))
                .is_some_and(|op| {
                    matches!(
                        op,
                        "==" | "!="
                            | "<"
                            | "<="
                            | ">"
                            | ">="
                            | "-"
                            | "/"
                            | "%"
                            | "&"
                            | "|"
                            | "^"
                            | "&&"
                            | "||"
                            | "<<"
                            | ">>"
                    )
                });
            self.code = numbered.map(DiagnosticCode::Number).or_else(|| {
                row.starts_with("error: linking with ")
                    .then_some(DiagnosticCode::Link)
            });
            return;
        }
        if !self.started {
            return;
        }
        if ["warning:", "warning[", "note:", "help:"]
            .iter()
            .any(|prefix| row.starts_with(prefix))
        {
            self.closed = true;
            return;
        }
        let detail = row.trim_start();
        if self.location.is_none() {
            self.location = detail.strip_prefix("--> ").and_then(|location| {
                let mut parts = location.rsplitn(3, ':');
                let column = parse_coordinate(parts.next()?, 5)?;
                let line = parse_coordinate(parts.next()?, 6)?;
                (!parts.next()?.is_empty()).then_some((line, column))
            });
        }
        if self.code.is_none()
            && self.eq_op_heading
            && detail == "= note: `#[deny(clippy::eq_op)]` on by default"
        {
            self.code = Some(DiagnosticCode::ClippyEqOp);
        }
    }

    pub(super) fn render(&self) -> String {
        let Some(code) = self.code else {
            return "unknown".to_owned();
        };
        let code = match code {
            DiagnosticCode::Number(n) => format!("E{n:04}"),
            DiagnosticCode::Link => "link".to_owned(),
            DiagnosticCode::ClippyEqOp => "clippy_eq_op".to_owned(),
        };
        match self.location {
            Some((line, column)) => format!("{code}:{line}:{column}"),
            None => code,
        }
    }
}

fn parse_coordinate(value: &str, max: usize) -> Option<u32> {
    (!value.is_empty() && value.len() <= max && value.bytes().all(|b| b.is_ascii_digit()))
        .then(|| value.parse::<u32>().ok())
        .flatten()
        .filter(|n| *n > 0)
}
