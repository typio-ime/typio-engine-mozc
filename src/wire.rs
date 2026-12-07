//! Minimal, zero-dependency Protobuf wire codec for `mozc.commands`.
//!
//! Field numbers, enum tags, and proto2 group wire types match upstream Mozc's
//! `commands.proto` exactly. Unknown fields (including nested groups) are
//! skipped safely for forward compatibility across `mozc_server` versions.

use std::fmt;

/// Protobuf wire types.
const WIRE_VARINT: u32 = 0;
const WIRE_I64: u32 = 1;
const WIRE_LEN: u32 = 2;
const WIRE_START_GROUP: u32 = 3;
const WIRE_END_GROUP: u32 = 4;
const WIRE_I32: u32 = 5;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WireError(String);

impl fmt::Display for WireError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for WireError {}

pub type WireResult<T> = std::result::Result<T, WireError>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(u32)]
pub enum CompositionMode {
    #[default]
    Direct = 0,
    Hiragana = 1,
    FullKatakana = 2,
    HalfAscii = 3,
    FullAscii = 4,
    HalfKatakana = 5,
}

impl CompositionMode {
    pub fn from_u32(v: u32) -> Self {
        match v {
            0 => Self::Direct,
            1 => Self::Hiragana,
            2 => Self::FullKatakana,
            3 => Self::HalfAscii,
            4 => Self::FullAscii,
            5 => Self::HalfKatakana,
            _ => Self::Direct,
        }
    }

    pub fn is_ascii(self) -> bool {
        matches!(self, Self::Direct | Self::HalfAscii | Self::FullAscii)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum InputCommandType {
    CreateSession = 1,
    DeleteSession = 2,
    SendKey = 3,
    SendCommand = 5,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum SpecialKey {
    On = 2,
    Space = 4,
    Enter = 5,
    Left = 6,
    Right = 7,
    Up = 8,
    Down = 9,
    Escape = 10,
    Del = 11,
    Backspace = 12,
    Henkan = 13,
    Muhenkan = 14,
    Kana = 15,
    Home = 16,
    End = 17,
    Tab = 18,
    F1 = 19,
    F2 = 20,
    F3 = 21,
    F4 = 22,
    F5 = 23,
    F6 = 24,
    F7 = 25,
    F8 = 26,
    F9 = 27,
    F10 = 28,
    F11 = 29,
    F12 = 30,
    PageUp = 31,
    PageDown = 32,
    Hankaku = 65,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum ModifierKey {
    Ctrl = 1,
    Alt = 2,
    Shift = 4,
    KeyDown = 8,
    KeyUp = 16,
}

#[derive(Debug, Clone, Default)]
pub struct MozcKeyEvent {
    pub key_code: Option<u32>,
    pub special_key: Option<SpecialKey>,
    pub modifier_keys: Vec<ModifierKey>,
    pub mode: Option<CompositionMode>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum SessionCommandType {
    Revert = 1,
    SwitchCompositionMode = 5,
    SubmitCandidate = 7,
    ResetContext = 10,
}

#[derive(Debug, Clone)]
pub struct SessionCommand {
    pub command_type: SessionCommandType,
    pub id: Option<i32>,
    pub composition_mode: Option<CompositionMode>,
}

#[derive(Debug, Clone)]
pub struct MozcInput {
    pub command_type: InputCommandType,
    pub id: Option<u64>,
    pub key: Option<MozcKeyEvent>,
    pub command: Option<SessionCommand>,
    pub delete_preceding_text: bool,
    pub process_id: Option<u32>,
}

impl MozcInput {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(64);
        write_varint_field(&mut out, 1, self.command_type as u64);
        if let Some(id) = self.id {
            write_varint_field(&mut out, 2, id);
        }
        if let Some(key) = &self.key {
            let mut buf = Vec::with_capacity(32);
            if let Some(code) = key.key_code {
                write_varint_field(&mut buf, 1, u64::from(code));
            }
            if let Some(sk) = key.special_key {
                write_varint_field(&mut buf, 3, sk as u64);
            }
            for &mk in &key.modifier_keys {
                write_varint_field(&mut buf, 4, mk as u64);
            }
            if let Some(mode) = key.mode {
                write_varint_field(&mut buf, 7, mode as u64);
            }
            write_bytes_field(&mut out, 3, &buf);
        }
        if let Some(cmd) = &self.command {
            let mut buf = Vec::with_capacity(16);
            write_varint_field(&mut buf, 1, cmd.command_type as u64);
            if let Some(id) = cmd.id {
                write_varint_field(&mut buf, 2, id as i64 as u64);
            }
            if let Some(mode) = cmd.composition_mode {
                write_varint_field(&mut buf, 3, mode as u64);
            }
            write_bytes_field(&mut out, 4, &buf);
        }
        if self.delete_preceding_text {
            let mut cap = Vec::with_capacity(4);
            write_varint_field(&mut cap, 1, 1);
            write_bytes_field(&mut out, 7, &cap);
        }
        if let Some(pid) = self.process_id {
            let mut app = Vec::with_capacity(12);
            write_varint_field(&mut app, 1, u64::from(pid));
            write_varint_field(&mut app, 2, u64::from(pid));
            write_bytes_field(&mut out, 8, &app);
        }
        out
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MozcResult {
    pub is_string: bool,
    pub value: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SegmentAnnotation {
    #[default]
    None,
    Underline,
    Highlight,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PreeditSegment {
    pub annotation: SegmentAnnotation,
    pub value: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MozcPreedit {
    pub cursor: u32,
    pub segments: Vec<PreeditSegment>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MozcAnnotation {
    pub description: Option<String>,
    pub shortcut: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MozcCandidate {
    pub index: u32,
    pub value: String,
    pub annotation: Option<MozcAnnotation>,
    pub id: Option<i32>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MozcCandidateWindow {
    pub focused_index: Option<u32>,
    pub size: u32,
    pub candidates: Vec<MozcCandidate>,
    pub page_size: Option<u32>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MozcStatus {
    pub activated: Option<bool>,
    pub mode: Option<CompositionMode>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MozcOutput {
    pub id: Option<u64>,
    pub mode: Option<CompositionMode>,
    pub consumed: bool,
    pub result: Option<MozcResult>,
    pub preedit: Option<MozcPreedit>,
    pub candidate_window: Option<MozcCandidateWindow>,
    pub error_code: u32,
    pub status: Option<MozcStatus>,
}

impl MozcOutput {
    pub fn decode(data: &[u8]) -> WireResult<Self> {
        let mut reader = Reader::new(data);
        let mut output = Self::default();
        while !reader.is_empty() {
            let (field, wire) = reader.read_tag()?;
            match (field, wire) {
                (1, WIRE_VARINT) => output.id = Some(reader.read_varint()?),
                (2, WIRE_VARINT) => {
                    output.mode = Some(CompositionMode::from_u32(reader.read_varint()? as u32));
                }
                (3, WIRE_VARINT) => output.consumed = reader.read_varint()? != 0,
                (4, WIRE_LEN) => output.result = Some(decode_result(reader.read_bytes()?)?),
                (5, WIRE_LEN) => output.preedit = Some(decode_preedit(reader.read_bytes()?)?),
                (6, WIRE_LEN) => {
                    output.candidate_window = Some(decode_candidate_window(reader.read_bytes()?)?);
                }
                (11, WIRE_VARINT) => output.error_code = reader.read_varint()? as u32,
                (13, WIRE_LEN) => output.status = Some(decode_status(reader.read_bytes()?)?),
                _ => reader.skip(field, wire)?,
            }
        }
        Ok(output)
    }
}

fn decode_result(data: &[u8]) -> WireResult<MozcResult> {
    let mut reader = Reader::new(data);
    let mut res = MozcResult::default();
    while !reader.is_empty() {
        let (field, wire) = reader.read_tag()?;
        match (field, wire) {
            (1, WIRE_VARINT) => res.is_string = reader.read_varint()? == 1,
            (2, WIRE_LEN) => res.value = reader.read_string()?,
            _ => reader.skip(field, wire)?,
        }
    }
    Ok(res)
}

fn decode_preedit(data: &[u8]) -> WireResult<MozcPreedit> {
    let mut reader = Reader::new(data);
    let mut preedit = MozcPreedit::default();
    while !reader.is_empty() {
        let (field, wire) = reader.read_tag()?;
        match (field, wire) {
            (1, WIRE_VARINT) => preedit.cursor = reader.read_varint()? as u32,
            (2, WIRE_START_GROUP) => {
                preedit.segments.push(decode_segment_group(&mut reader)?);
            }
            _ => reader.skip(field, wire)?,
        }
    }
    Ok(preedit)
}

fn decode_segment_group(reader: &mut Reader<'_>) -> WireResult<PreeditSegment> {
    let mut seg = PreeditSegment::default();
    while !reader.is_empty() {
        let (field, wire) = reader.read_tag()?;
        if field == 2 && wire == WIRE_END_GROUP {
            return Ok(seg);
        }
        match (field, wire) {
            (3, WIRE_VARINT) => {
                seg.annotation = match reader.read_varint()? {
                    0 => SegmentAnnotation::None,
                    2 => SegmentAnnotation::Highlight,
                    _ => SegmentAnnotation::Underline,
                };
            }
            (4, WIRE_LEN) => seg.value = reader.read_string()?,
            _ => reader.skip(field, wire)?,
        }
    }
    Err(WireError("unterminated Preedit.Segment group".into()))
}

fn decode_candidate_window(data: &[u8]) -> WireResult<MozcCandidateWindow> {
    let mut reader = Reader::new(data);
    let mut win = MozcCandidateWindow::default();
    while !reader.is_empty() {
        let (field, wire) = reader.read_tag()?;
        match (field, wire) {
            (1, WIRE_VARINT) => win.focused_index = Some(reader.read_varint()? as u32),
            (2, WIRE_VARINT) => win.size = reader.read_varint()? as u32,
            (3, WIRE_START_GROUP) => {
                win.candidates.push(decode_candidate_group(&mut reader)?);
            }
            (18, WIRE_VARINT) => win.page_size = Some(reader.read_varint()? as u32),
            _ => reader.skip(field, wire)?,
        }
    }
    Ok(win)
}

fn decode_candidate_group(reader: &mut Reader<'_>) -> WireResult<MozcCandidate> {
    let mut cand = MozcCandidate::default();
    while !reader.is_empty() {
        let (field, wire) = reader.read_tag()?;
        if field == 3 && wire == WIRE_END_GROUP {
            return Ok(cand);
        }
        match (field, wire) {
            (4, WIRE_VARINT) => cand.index = reader.read_varint()? as u32,
            (5, WIRE_LEN) => cand.value = reader.read_string()?,
            (7, WIRE_LEN) => cand.annotation = Some(decode_annotation(reader.read_bytes()?)?),
            (9, WIRE_VARINT) => cand.id = Some(reader.read_varint()? as i32),
            _ => reader.skip(field, wire)?,
        }
    }
    Err(WireError(
        "unterminated CandidateWindow.Candidate group".into(),
    ))
}

fn decode_annotation(data: &[u8]) -> WireResult<MozcAnnotation> {
    let mut reader = Reader::new(data);
    let mut ann = MozcAnnotation::default();
    while !reader.is_empty() {
        let (field, wire) = reader.read_tag()?;
        match (field, wire) {
            (3, WIRE_LEN) => ann.description = Some(reader.read_string()?),
            (4, WIRE_LEN) => ann.shortcut = Some(reader.read_string()?),
            _ => reader.skip(field, wire)?,
        }
    }
    Ok(ann)
}

fn decode_status(data: &[u8]) -> WireResult<MozcStatus> {
    let mut reader = Reader::new(data);
    let mut status = MozcStatus::default();
    while !reader.is_empty() {
        let (field, wire) = reader.read_tag()?;
        match (field, wire) {
            (1, WIRE_VARINT) => status.activated = Some(reader.read_varint()? != 0),
            (2, WIRE_VARINT) => {
                status.mode = Some(CompositionMode::from_u32(reader.read_varint()? as u32));
            }
            _ => reader.skip(field, wire)?,
        }
    }
    Ok(status)
}

fn write_varint(out: &mut Vec<u8>, mut value: u64) {
    loop {
        let byte = (value & 0x7f) as u8;
        value >>= 7;
        if value == 0 {
            out.push(byte);
            break;
        }
        out.push(byte | 0x80);
    }
}

fn write_varint_field(out: &mut Vec<u8>, field: u32, value: u64) {
    write_varint(out, u64::from((field << 3) | WIRE_VARINT));
    write_varint(out, value);
}

fn write_bytes_field(out: &mut Vec<u8>, field: u32, bytes: &[u8]) {
    write_varint(out, u64::from((field << 3) | WIRE_LEN));
    write_varint(out, bytes.len() as u64);
    out.extend_from_slice(bytes);
}

struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    fn is_empty(&self) -> bool {
        self.pos >= self.data.len()
    }

    fn read_varint(&mut self) -> WireResult<u64> {
        let mut result = 0u64;
        let mut shift = 0u32;
        while self.pos < self.data.len() {
            let byte = self.data[self.pos];
            self.pos += 1;
            result |= u64::from(byte & 0x7f)
                .checked_shl(shift)
                .ok_or_else(|| WireError("varint overflow".into()))?;
            if byte & 0x80 == 0 {
                return Ok(result);
            }
            shift += 7;
            if shift >= 64 {
                return Err(WireError("varint exceeds 64 bits".into()));
            }
        }
        Err(WireError("truncated varint".into()))
    }

    fn read_tag(&mut self) -> WireResult<(u32, u32)> {
        let tag = self.read_varint()?;
        let field = (tag >> 3) as u32;
        let wire = (tag & 0x07) as u32;
        if field == 0 {
            return Err(WireError("invalid protobuf field number 0".into()));
        }
        Ok((field, wire))
    }

    fn read_bytes(&mut self) -> WireResult<&'a [u8]> {
        let len = self.read_varint()? as usize;
        let end = self
            .pos
            .checked_add(len)
            .ok_or_else(|| WireError("length overflow".into()))?;
        if end > self.data.len() {
            return Err(WireError("truncated length-delimited field".into()));
        }
        let slice = &self.data[self.pos..end];
        self.pos = end;
        Ok(slice)
    }

    fn read_string(&mut self) -> WireResult<String> {
        let bytes = self.read_bytes()?;
        Ok(String::from_utf8_lossy(bytes).into_owned())
    }

    fn skip(&mut self, start_field: u32, wire: u32) -> WireResult<()> {
        match wire {
            WIRE_VARINT => {
                self.read_varint()?;
                Ok(())
            }
            WIRE_I64 => self.skip_fixed(8),
            WIRE_LEN => {
                self.read_bytes()?;
                Ok(())
            }
            WIRE_START_GROUP => {
                while !self.is_empty() {
                    let (f, w) = self.read_tag()?;
                    if f == start_field && w == WIRE_END_GROUP {
                        return Ok(());
                    }
                    self.skip(f, w)?;
                }
                Err(WireError("unterminated unknown group".into()))
            }
            WIRE_I32 => self.skip_fixed(4),
            other => Err(WireError(format!("invalid wire type {other}"))),
        }
    }

    fn skip_fixed(&mut self, len: usize) -> WireResult<()> {
        let end = self
            .pos
            .checked_add(len)
            .ok_or_else(|| WireError("fixed skip overflow".into()))?;
        if end > self.data.len() {
            return Err(WireError("truncated fixed-width field".into()));
        }
        self.pos = end;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_create_session_and_decodes_grouped_output() {
        let input = MozcInput {
            command_type: InputCommandType::CreateSession,
            id: None,
            key: None,
            command: None,
            delete_preceding_text: true,
            process_id: Some(1234),
        };
        let encoded = input.encode();
        assert!(!encoded.is_empty());

        // Hand-craft a Mozc Output with proto2 Preedit.Segment group and CandidateWindow.Candidate group.
        let mut preedit = Vec::new();
        write_varint_field(&mut preedit, 1, 2); // cursor = 2
        write_varint(&mut preedit, (2 << 3) | WIRE_START_GROUP as u64);
        write_varint_field(&mut preedit, 3, 2); // HIGHLIGHT
        write_bytes_field(&mut preedit, 4, "日本".as_bytes());
        write_varint(&mut preedit, (2 << 3) | WIRE_END_GROUP as u64);

        let mut ann = Vec::new();
        write_bytes_field(&mut ann, 3, "country".as_bytes());
        write_bytes_field(&mut ann, 4, "1".as_bytes());

        let mut cwin = Vec::new();
        write_varint_field(&mut cwin, 1, 0); // focused_index = 0
        write_varint_field(&mut cwin, 2, 1); // size = 1
        write_varint(&mut cwin, (3 << 3) | WIRE_START_GROUP as u64);
        write_varint_field(&mut cwin, 4, 0); // index = 0
        write_bytes_field(&mut cwin, 5, "日本".as_bytes());
        write_bytes_field(&mut cwin, 7, &ann);
        write_varint_field(&mut cwin, 9, 42); // id = 42
        write_varint(&mut cwin, (3 << 3) | WIRE_END_GROUP as u64);
        write_varint_field(&mut cwin, 18, 9); // page_size = 9

        let mut out_bytes = Vec::new();
        write_varint_field(&mut out_bytes, 1, 999);
        write_varint_field(&mut out_bytes, 2, CompositionMode::Hiragana as u64);
        write_varint_field(&mut out_bytes, 3, 1);
        write_bytes_field(&mut out_bytes, 5, &preedit);
        write_bytes_field(&mut out_bytes, 6, &cwin);

        let decoded = MozcOutput::decode(&out_bytes).unwrap();
        assert_eq!(decoded.id, Some(999));
        assert_eq!(decoded.mode, Some(CompositionMode::Hiragana));
        assert!(decoded.consumed);
        let p = decoded.preedit.unwrap();
        assert_eq!(p.cursor, 2);
        assert_eq!(p.segments.len(), 1);
        assert_eq!(p.segments[0].value, "日本");
        assert_eq!(p.segments[0].annotation, SegmentAnnotation::Highlight);
        let cw = decoded.candidate_window.unwrap();
        assert_eq!(cw.candidates.len(), 1);
        assert_eq!(cw.candidates[0].value, "日本");
        assert_eq!(cw.candidates[0].id, Some(42));
        assert_eq!(
            cw.candidates[0]
                .annotation
                .as_ref()
                .unwrap()
                .description
                .as_deref(),
            Some("country")
        );
    }
}
