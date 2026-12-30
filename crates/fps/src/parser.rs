use std::collections::{HashMap, HashSet};

/// One presentation event decoded from PresentMon's default CSV stream.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PresentMonFrame {
    pub application: String,
    pub process_id: i32,
    pub swap_chain_address: String,
    pub ms_between_presents: f64,
    pub vid_pn_source_id: Option<i32>,
    pub present_qpc: i64,
    pub displayed: bool,
    pub generated: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Field {
    Application,
    Process,
    SwapChain,
    Interval,
    Display,
    PresentId,
    Qpc,
    DisplayLatency,
    FrameType,
}

/// Stateful parser for the columns emitted by PresentMon 2.6.
#[derive(Debug, Default)]
pub struct PresentMonCsvParser {
    fields: HashMap<usize, Field>,
    identifiers: HashSet<String>,
    required_index: usize,
    has_present_qpc: bool,
}

impl PresentMonCsvParser {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn has_header(&self) -> bool {
        !self.fields.is_empty()
    }

    pub fn has_present_qpc(&self) -> bool {
        self.has_present_qpc
    }

    pub fn try_read_header(&mut self, line: &str) -> bool {
        let input = line.trim_start_matches('\u{feff}');
        if !input.to_ascii_lowercase().starts_with("application,") {
            return false;
        }
        let mut fields = HashMap::new();
        for (index, name) in split_csv(input).into_iter().enumerate() {
            let field = match name.trim().to_ascii_uppercase().as_str() {
                "APPLICATION" => Some(Field::Application),
                "PROCESSID" => Some(Field::Process),
                "SWAPCHAINADDRESS" => Some(Field::SwapChain),
                "MSBETWEENPRESENTS" => Some(Field::Interval),
                "VIDPNSOURCEID" => Some(Field::Display),
                "PRESENTID" => Some(Field::PresentId),
                "TIMEINQPC" | "QPCTIME" => Some(Field::Qpc),
                "MSUNTILDISPLAYED" => Some(Field::DisplayLatency),
                "FRAMETYPE" => Some(Field::FrameType),
                _ => None,
            };
            if let Some(field) = field
                && !fields.values().any(|existing| *existing == field)
            {
                fields.insert(index, field);
            }
        }
        if !fields.values().any(|f| *f == Field::Process)
            || !fields.values().any(|f| *f == Field::Interval)
            || !fields.values().any(|f| *f == Field::SwapChain)
        {
            return false;
        }
        self.required_index = fields
            .iter()
            .filter(|(_, field)| {
                matches!(
                    field,
                    Field::Application | Field::Process | Field::SwapChain | Field::Interval | Field::Qpc
                )
            })
            .map(|(index, _)| *index)
            .max()
            .unwrap_or(0);
        self.has_present_qpc = fields.values().any(|field| *field == Field::Qpc);
        self.fields = fields;
        true
    }

    pub fn try_parse(&mut self, line: &str) -> Option<PresentMonFrame> {
        if !self.has_header() || line.trim().is_empty() {
            return None;
        }
        let values = split_csv(line);
        let mut application = String::new();
        let mut swap_chain = String::new();
        let mut process_id = 0i32;
        let mut interval = 0.0f64;
        let mut display = None;
        let mut present_id = 0u64;
        let mut qpc = 0i64;
        let mut displayed = false;
        let mut generated = false;
        for (index, raw) in values.iter().enumerate() {
            let Some(field) = self.fields.get(&index).copied() else {
                continue;
            };
            let value = raw.trim();
            match field {
                Field::Application => {
                    application = self.intern(&value.replace("\"\"", "\""));
                }
                Field::Process => {
                    process_id = value.parse().ok()?;
                }
                Field::SwapChain => {
                    swap_chain = self.intern(value);
                }
                Field::Interval => {
                    interval = value.parse().unwrap_or(0.0);
                }
                Field::Display => {
                    if let Ok(source) = value.parse::<i32>()
                        && source >= 0
                    {
                        display = Some(source);
                    }
                }
                Field::PresentId => {
                    present_id = value.parse().unwrap_or(0);
                }
                Field::Qpc => {
                    qpc = value.parse().ok()?;
                    if qpc <= 0 {
                        return None;
                    }
                }
                Field::DisplayLatency => {
                    displayed = value
                        .parse::<f64>()
                        .is_ok_and(|latency| latency.is_finite() && latency > 0.0);
                }
                Field::FrameType => {
                    generated = matches!(
                        value.to_ascii_lowercase().as_str(),
                        "intel xess-fg" | "amd afmf" | "repeated"
                    );
                }
            }
        }
        if values.len() <= self.required_index
            || process_id <= 0
            || swap_chain.is_empty()
            || (self.has_present_qpc && qpc == 0)
        {
            return None;
        }
        if qpc > 0 && present_id == 0 {
            display = None;
        }
        Some(PresentMonFrame {
            application,
            process_id,
            swap_chain_address: swap_chain,
            ms_between_presents: interval,
            vid_pn_source_id: display,
            present_qpc: qpc,
            displayed,
            generated,
        })
    }

    fn intern(&mut self, value: &str) -> String {
        if let Some(existing) = self.identifiers.get(value) {
            return existing.clone();
        }
        if self.identifiers.len() >= 256 {
            self.identifiers.clear();
        }
        let owned = value.to_string();
        self.identifiers.insert(owned.clone());
        owned
    }
}

fn split_csv(line: &str) -> Vec<String> {
    let mut result = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    let mut chars = line.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '"' {
            if quoted && chars.peek() == Some(&'"') {
                current.push('"');
                chars.next();
            } else {
                quoted = !quoted;
            }
        } else if ch == ',' && !quoted {
            result.push(std::mem::take(&mut current));
        } else {
            current.push(ch);
        }
    }
    result.push(current);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_presentmon_26_columns_and_quotes() {
        let mut parser = PresentMonCsvParser::new();
        assert!(parser.try_read_header(
            "Application,ProcessID,SwapChainAddress,PresentRuntime,PresentSyncInterval,PresentFlags,AllowsTearing,PresentMode,FrameType,SyncInterval,PresentFlags2,MsBetweenPresents,MsBetweenDisplayChange,MsInPresentAPI,MsUntilRenderComplete,MsUntilDisplayed,QPCTime,PresentID,VidPnSourceID"
        ));
        assert!(parser.has_present_qpc());
        let frame = parser
            .try_parse(
                "\"game, \"\"quoted\"\".exe\",4242,0xABC,0,0,0,0,0,0,0,0,16.67,0,1,2,12.5,123456789,99,0",
            )
            .unwrap();
        assert_eq!(frame.application, "game, \"quoted\".exe");
        assert_eq!(frame.process_id, 4242);
        assert_eq!(frame.swap_chain_address, "0xABC");
        assert_eq!(frame.vid_pn_source_id, Some(0));
        assert!(frame.displayed);
        assert!(!frame.generated);
    }

    #[test]
    fn rejects_rows_without_qpc_or_process() {
        let mut parser = PresentMonCsvParser::new();
        assert!(parser.try_read_header("Application,ProcessID,SwapChainAddress,MsBetweenPresents,QPCTime,PresentID,VidPnSourceID,FrameType"));
        assert!(parser.try_parse("game.exe,0,0x1,16,100,1,0,").is_none());
        assert!(parser.try_parse("game.exe,10,0x1,16,0,1,0,").is_none());
        let generated = parser.try_parse("game.exe,10,0x1,16,100,1,0,AMD AFMF").unwrap();
        assert!(generated.generated);
    }
}
