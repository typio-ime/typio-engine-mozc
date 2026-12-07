//! Production Japanese input engine powered by `mozc_server`.
//!
//! Speaks Typio Engine Protocol v2 on `fd 3` and communicates with
//! `mozc_server` over Unix domain socket IPC using zero-dependency protobuf
//! wire encoding.

mod ipc;
mod wire;

use ipc::{DEFAULT_SERVER_PATH, MozcClient};
use std::collections::HashMap;
use std::fs::{self, File};
use std::os::fd::FromRawFd;
use std::path::Path;
use typio_engine_protocol::{
    Availability, Candidate, Command, Composition, ENGINE_PROTOCOL_FD, EngineHello, EngineKind,
    Frame, HostHello, KeyEvent, KeyResult, KeyState, MOD_ALT, MOD_CTRL, MOD_SHIFT, MessageType,
    Mode, ModeSalience, PreeditFormat, PreeditSegment, Reply, ReplyRecord, Request, SchemaDefault,
    SchemaField, read_frame, write_frame,
};
use wire::{
    CompositionMode, InputCommandType, ModifierKey, MozcInput, MozcKeyEvent, MozcOutput,
    SegmentAnnotation, SessionCommand, SessionCommandType, SpecialKey,
};

const DEFAULT_PAGE_SIZE: i32 = 9;

const ALL_MODES: &[CompositionMode] = &[
    CompositionMode::Hiragana,
    CompositionMode::FullKatakana,
    CompositionMode::HalfKatakana,
    CompositionMode::FullAscii,
    CompositionMode::HalfAscii,
    CompositionMode::Direct,
];

struct MozcSession {
    session_id: u64,
    mode: CompositionMode,
    composing: bool,
    candidate_ids: Vec<i32>,
}

struct MozcEngine {
    client: MozcClient,
    config_dir: String,
    sessions: HashMap<u64, MozcSession>,
}

impl MozcEngine {
    fn new(config_dir: String) -> Self {
        let server_path = load_server_path(&config_dir);
        Self {
            client: MozcClient::new(server_path),
            config_dir,
            sessions: HashMap::new(),
        }
    }

    fn reload_config(&mut self) {
        let server_path = load_server_path(&self.config_dir);
        self.client.set_server_path(server_path);
    }

    fn shutdown_all_sessions(&mut self) {
        let ids: Vec<u64> = self.sessions.drain().map(|(_, s)| s.session_id).collect();
        for sid in ids {
            self.client.delete_session(sid);
        }
    }

    fn ensure_session(&mut self, context_id: u64) -> Option<u64> {
        if let Some(session) = self.sessions.get(&context_id) {
            return Some(session.session_id);
        }
        let session_id = self.client.create_session()?;
        let mut session = MozcSession {
            session_id,
            mode: CompositionMode::Direct,
            composing: false,
            candidate_ids: Vec::new(),
        };
        // Activate into Hiragana so typing works immediately on focus/first key.
        let _ = activate_session(&mut self.client, &mut session);
        self.sessions.insert(context_id, session);
        Some(session_id)
    }

    fn handle_focus_in(&mut self, context_id: u64) -> Vec<ReplyRecord> {
        let mut records = vec![ReplyRecord::Ok];
        if self.ensure_session(context_id).is_some()
            && let Some(session) = self.sessions.get(&context_id)
        {
            records.push(ReplyRecord::ActiveMode(mode_to_wire(session.mode, true)));
        }
        records
    }

    fn handle_focus_out(&mut self, context_id: u64) -> Vec<ReplyRecord> {
        if let Some(session) = self.sessions.get_mut(&context_id) {
            let cmd = SessionCommand {
                command_type: SessionCommandType::Revert,
                id: None,
                composition_mode: None,
            };
            let _ = send_command(&mut self.client, session.session_id, cmd);
            session.composing = false;
            session.candidate_ids.clear();
        }
        vec![ReplyRecord::Clear, ReplyRecord::Ok]
    }

    fn handle_reset(&mut self, context_id: u64) -> Vec<ReplyRecord> {
        if let Some(session) = self.sessions.get_mut(&context_id) {
            let cmd = SessionCommand {
                command_type: SessionCommandType::ResetContext,
                id: None,
                composition_mode: None,
            };
            let _ = send_command(&mut self.client, session.session_id, cmd);
            session.composing = false;
            session.candidate_ids.clear();
        }
        vec![ReplyRecord::Clear, ReplyRecord::Ok]
    }

    fn handle_process_key(&mut self, event: &KeyEvent) -> Vec<ReplyRecord> {
        // Escape with active composition clears immediately.
        if event.state == KeyState::Press
            && event.keysym == 0xff1b
            && self
                .sessions
                .get(&event.context_id)
                .is_some_and(|s| s.composing)
        {
            let mut records = self.handle_reset(event.context_id);
            records.insert(0, ReplyRecord::KeyResult(KeyResult::Handled));
            return records;
        }

        if self.ensure_session(event.context_id).is_none() {
            return vec![ReplyRecord::KeyResult(KeyResult::NotHandled)];
        }
        let session = self.sessions.get_mut(&event.context_id).unwrap();

        let Some(mozc_key) = build_mozc_key_event(event) else {
            return vec![ReplyRecord::KeyResult(KeyResult::NotHandled)];
        };

        let output = match send_key(&mut self.client, session.session_id, mozc_key) {
            Ok(out) => out,
            Err(_) => {
                // Server may have restarted; drop stale session so next key recreates it.
                self.sessions.remove(&event.context_id);
                return vec![ReplyRecord::KeyResult(KeyResult::NotHandled)];
            }
        };

        if !output.consumed {
            return vec![ReplyRecord::KeyResult(KeyResult::NotHandled)];
        }

        let mut records = vec![ReplyRecord::KeyResult(KeyResult::Handled)];
        sync_output_records(&output, session, &mut records);
        records.push(ReplyRecord::ActiveMode(mode_to_wire(session.mode, true)));
        records
    }

    fn handle_commit_candidate(&mut self, context_id: u64, index: i32) -> Vec<ReplyRecord> {
        let Some(session) = self.sessions.get_mut(&context_id) else {
            return vec![ReplyRecord::Error("no active session".to_string())];
        };
        let cand_id = usize::try_from(index)
            .ok()
            .and_then(|i| session.candidate_ids.get(i).copied())
            .unwrap_or(index);
        let cmd = SessionCommand {
            command_type: SessionCommandType::SubmitCandidate,
            id: Some(cand_id),
            composition_mode: None,
        };
        match send_command(&mut self.client, session.session_id, cmd) {
            Ok(output) => {
                let mut records = Vec::new();
                sync_output_records(&output, session, &mut records);
                records.push(ReplyRecord::ActiveMode(mode_to_wire(session.mode, true)));
                records.push(ReplyRecord::Ok);
                records
            }
            Err(err) => vec![ReplyRecord::Error(format!(
                "submit candidate failed: {err}"
            ))],
        }
    }

    fn handle_get_active_mode(&mut self, context_id: u64) -> Vec<ReplyRecord> {
        let mode = self
            .sessions
            .get(&context_id)
            .map(|s| s.mode)
            .unwrap_or(CompositionMode::Hiragana);
        vec![ReplyRecord::ActiveMode(mode_to_wire(mode, true))]
    }

    fn handle_set_active_mode(
        &mut self,
        context_id: u64,
        mode_id: Option<&str>,
    ) -> Vec<ReplyRecord> {
        if self.ensure_session(context_id).is_none() {
            return vec![ReplyRecord::Error("mozc_server unavailable".to_string())];
        }
        let session = self.sessions.get_mut(&context_id).unwrap();
        let target = match mode_id {
            Some(id) => match mode_from_id(id) {
                Some(m) => m,
                None => {
                    return vec![ReplyRecord::Error(format!(
                        "NOT_FOUND\tunknown mode '{id}'"
                    ))];
                }
            },
            None => next_mode(session.mode),
        };
        let cmd = SessionCommand {
            command_type: SessionCommandType::SwitchCompositionMode,
            id: None,
            composition_mode: Some(target),
        };
        match send_command(&mut self.client, session.session_id, cmd) {
            Ok(output) => {
                update_session_mode(session, &output);
                session.mode = target;
                let mut records = Vec::new();
                sync_output_records(&output, session, &mut records);
                records.push(ReplyRecord::ActiveMode(mode_to_wire(session.mode, true)));
                records.push(ReplyRecord::Ok);
                records
            }
            Err(err) => vec![ReplyRecord::Error(format!("switch mode failed: {err}"))],
        }
    }
}

fn activate_session(client: &mut MozcClient, session: &mut MozcSession) -> bool {
    let key = MozcKeyEvent {
        key_code: None,
        special_key: Some(SpecialKey::On),
        modifier_keys: vec![ModifierKey::KeyDown],
        mode: Some(CompositionMode::Hiragana),
    };
    if let Ok(output) = send_key(client, session.session_id, key) {
        update_session_mode(session, &output);
        return !session.mode.is_ascii();
    }
    false
}

fn send_key(
    client: &mut MozcClient,
    session_id: u64,
    key: MozcKeyEvent,
) -> std::io::Result<MozcOutput> {
    let input = MozcInput {
        command_type: InputCommandType::SendKey,
        id: Some(session_id),
        key: Some(key),
        command: None,
        delete_preceding_text: false,
        process_id: None,
    };
    client.call(&input)
}

fn send_command(
    client: &mut MozcClient,
    session_id: u64,
    command: SessionCommand,
) -> std::io::Result<MozcOutput> {
    let input = MozcInput {
        command_type: InputCommandType::SendCommand,
        id: Some(session_id),
        key: None,
        command: Some(command),
        delete_preceding_text: false,
        process_id: None,
    };
    client.call(&input)
}

fn update_session_mode(session: &mut MozcSession, output: &MozcOutput) {
    if let Some(mode) = output.mode {
        session.mode = mode;
    } else if let Some(mode) = output.status.as_ref().and_then(|s| s.mode) {
        session.mode = mode;
    }
}

fn sync_output_records(
    output: &MozcOutput,
    session: &mut MozcSession,
    records: &mut Vec<ReplyRecord>,
) {
    update_session_mode(session, output);

    if let Some(res) = &output.result
        && res.is_string
        && !res.value.is_empty()
    {
        records.push(ReplyRecord::Commit(res.value.clone()));
    }

    let mut comp = Composition {
        selected: -1,
        ..Composition::default()
    };
    let mut has_preedit = false;
    let mut has_candidates = false;

    if let Some(preedit) = &output.preedit
        && !preedit.segments.is_empty()
    {
        comp.segments = preedit
            .segments
            .iter()
            .map(|seg| PreeditSegment {
                text: seg.value.clone(),
                format: match seg.annotation {
                    SegmentAnnotation::None => PreeditFormat::None,
                    SegmentAnnotation::Underline => PreeditFormat::Underline,
                    SegmentAnnotation::Highlight => PreeditFormat::Highlight,
                },
            })
            .collect();
        comp.cursor_pos = preedit.cursor as i32;
        has_preedit = true;
    }

    session.candidate_ids.clear();
    if let Some(cwin) = &output.candidate_window
        && !cwin.candidates.is_empty()
    {
        let page_size = cwin
            .page_size
            .map(|v| v as i32)
            .filter(|&v| v > 0)
            .unwrap_or(DEFAULT_PAGE_SIZE);
        let count = cwin.candidates.len() as i32;
        let total = if cwin.size > 0 {
            cwin.size as i32
        } else {
            count
        };
        let first_index = cwin.candidates[0].index as i32;
        let focused = cwin.focused_index.map(|v| v as i32).unwrap_or(-1);

        comp.candidates = cwin
            .candidates
            .iter()
            .enumerate()
            .map(|(i, cw)| {
                session.candidate_ids.push(cw.id.unwrap_or(cw.index as i32));
                let comment = cw.annotation.as_ref().and_then(|a| a.description.clone());
                let label = cw
                    .annotation
                    .as_ref()
                    .and_then(|a| a.shortcut.clone())
                    .or_else(|| Some(((i as i32 % page_size) + 1).to_string()));
                Candidate {
                    text: cw.value.clone(),
                    comment,
                    label,
                }
            })
            .collect();
        comp.page = first_index / page_size;
        comp.page_size = page_size;
        comp.total = total;
        comp.selected = if focused >= 0 {
            focused - first_index
        } else {
            -1
        };
        comp.has_prev = first_index > 0;
        comp.has_next = first_index + count < total;
        has_candidates = true;
    }

    if has_preedit || has_candidates {
        session.composing = true;
        records.push(ReplyRecord::Composition(comp));
    } else {
        session.composing = false;
        records.push(ReplyRecord::Clear);
    }
}

fn map_special_key(keysym: u32) -> Option<SpecialKey> {
    Some(match keysym {
        0x0020 => SpecialKey::Space,
        0xff0d | 0xff8d => SpecialKey::Enter,
        0xff08 => SpecialKey::Backspace,
        0xffff => SpecialKey::Del,
        0xff1b => SpecialKey::Escape,
        0xff09 => SpecialKey::Tab,
        0xff51 => SpecialKey::Left,
        0xff52 => SpecialKey::Up,
        0xff53 => SpecialKey::Right,
        0xff54 => SpecialKey::Down,
        0xff50 => SpecialKey::Home,
        0xff57 => SpecialKey::End,
        0xff55 => SpecialKey::PageUp,
        0xff56 => SpecialKey::PageDown,
        0xffbe => SpecialKey::F1,
        0xffbf => SpecialKey::F2,
        0xffc0 => SpecialKey::F3,
        0xffc1 => SpecialKey::F4,
        0xffc2 => SpecialKey::F5,
        0xffc3 => SpecialKey::F6,
        0xffc4 => SpecialKey::F7,
        0xffc5 => SpecialKey::F8,
        0xffc6 => SpecialKey::F9,
        0xffc7 => SpecialKey::F10,
        0xffc8 => SpecialKey::F11,
        0xffc9 => SpecialKey::F12,
        0xff22 => SpecialKey::Muhenkan,
        0xff23 | 0xff24 => SpecialKey::Henkan,
        0xff25 | 0xff27 | 0xff31 => SpecialKey::Kana,
        0xff2a => SpecialKey::Hankaku,
        0xff30 => SpecialKey::On,
        _ => return None,
    })
}

fn is_modifier_only(keysym: u32) -> bool {
    matches!(
        keysym,
        0xffe1..=0xffee // Shift, Control, Caps, Meta, Alt, Super, Hyper
    )
}

fn build_mozc_key_event(event: &KeyEvent) -> Option<MozcKeyEvent> {
    let mut key = MozcKeyEvent::default();
    let mut has_content = false;

    if let Some(sk) = map_special_key(event.keysym) {
        key.special_key = Some(sk);
        has_content = true;
    } else if (0x20..=0x7e).contains(&event.keysym) {
        key.key_code = Some(event.keysym);
        has_content = true;
    }

    if event.modifiers & MOD_SHIFT != 0 {
        key.modifier_keys.push(ModifierKey::Shift);
    }
    if event.modifiers & MOD_CTRL != 0 {
        key.modifier_keys.push(ModifierKey::Ctrl);
    }
    if event.modifiers & MOD_ALT != 0 {
        key.modifier_keys.push(ModifierKey::Alt);
    }
    if event.state == KeyState::Release {
        key.modifier_keys.push(ModifierKey::KeyUp);
    }

    if !has_content && is_modifier_only(event.keysym) {
        has_content = true;
    }

    has_content.then_some(key)
}

fn mode_to_wire(mode: CompositionMode, is_active: bool) -> Mode {
    let (id, label, display_label, icon, salience) = match mode {
        CompositionMode::Hiragana => (
            "hiragana",
            "Hiragana",
            "あ",
            "typio-mozc-symbolic",
            ModeSalience::Notable,
        ),
        CompositionMode::FullKatakana => (
            "katakana",
            "Katakana",
            "ア",
            "typio-mozc-katakana-symbolic",
            ModeSalience::Notable,
        ),
        CompositionMode::HalfKatakana => (
            "half_katakana",
            "Half-width Katakana",
            "ｱ",
            "typio-mozc-half-katakana-symbolic",
            ModeSalience::Notable,
        ),
        CompositionMode::FullAscii => (
            "full_ascii",
            "Full-width ASCII",
            "Ａ",
            "typio-mozc-full-ascii-symbolic",
            ModeSalience::Quiet,
        ),
        CompositionMode::HalfAscii => (
            "half_ascii",
            "Half-width ASCII",
            "A",
            "typio-mozc-half-ascii-symbolic",
            ModeSalience::Quiet,
        ),
        CompositionMode::Direct => (
            "direct",
            "Direct",
            "A",
            "typio-mozc-direct-symbolic",
            ModeSalience::Quiet,
        ),
    };
    Mode {
        id: id.to_string(),
        label: label.to_string(),
        display_label: Some(display_label.to_string()),
        icon: Some(icon.to_string()),
        profile_id: None,
        profile_label: None,
        description: None,
        is_active,
        salience,
    }
}

fn mode_from_id(id: &str) -> Option<CompositionMode> {
    Some(match id {
        "hiragana" => CompositionMode::Hiragana,
        "katakana" => CompositionMode::FullKatakana,
        "half_katakana" => CompositionMode::HalfKatakana,
        "full_ascii" => CompositionMode::FullAscii,
        "half_ascii" => CompositionMode::HalfAscii,
        "direct" => CompositionMode::Direct,
        _ => return None,
    })
}

fn next_mode(mode: CompositionMode) -> CompositionMode {
    match mode {
        CompositionMode::Hiragana => CompositionMode::FullKatakana,
        CompositionMode::FullKatakana => CompositionMode::HalfKatakana,
        CompositionMode::HalfKatakana => CompositionMode::FullAscii,
        CompositionMode::FullAscii => CompositionMode::HalfAscii,
        CompositionMode::HalfAscii => CompositionMode::Direct,
        CompositionMode::Direct => CompositionMode::Hiragana,
    }
}

fn load_server_path(config_dir: &str) -> String {
    if config_dir.is_empty() {
        return DEFAULT_SERVER_PATH.to_string();
    }
    let path = Path::new(config_dir).join("core.toml");
    let Ok(contents) = fs::read_to_string(path) else {
        return DEFAULT_SERVER_PATH.to_string();
    };
    let mut in_mozc = false;
    for raw_line in contents.lines() {
        let line = raw_line.trim();
        if line.starts_with('[') && line.ends_with(']') {
            in_mozc = line == "[engines.mozc]";
            continue;
        }
        if !in_mozc || line.starts_with('#') {
            continue;
        }
        if let Some((key, value)) = line.split_once('=')
            && key.trim() == "server_path"
        {
            let trimmed = value.trim().trim_matches('"').trim_matches('\'');
            if !trimmed.is_empty() {
                return trimmed.to_string();
            }
        }
    }
    DEFAULT_SERVER_PATH.to_string()
}

fn mozc_schema() -> Vec<SchemaField> {
    vec![SchemaField {
        key: "engines.mozc.server_path".to_string(),
        default: SchemaDefault::String(DEFAULT_SERVER_PATH.to_string()),
        label: Some("Mozc Server Path".to_string()),
        section: Some("mozc".to_string()),
        minimum: 0,
        maximum: 0,
        step: 0,
        options: Vec::new(),
        runtime_property: None,
    }]
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let fd = std::env::var("TYPIO_ENGINE_FD")
        .ok()
        .and_then(|v| v.parse::<i32>().ok())
        .unwrap_or(ENGINE_PROTOCOL_FD);
    let mut channel = unsafe { File::from_raw_fd(fd) };

    let hello = EngineHello {
        engine: "mozc".to_string(),
        kind: EngineKind::Keyboard,
        schema: mozc_schema(),
    };
    write_frame(
        &mut channel,
        &Frame::new(MessageType::EngineHello, 0, hello.encode()),
    )?;

    let host_frame = match read_frame(&mut channel) {
        Ok(frame) => frame,
        Err(typio_engine_protocol::ProtocolError::Io(_)) => return Ok(()),
        Err(err) => return Err(err.into()),
    };
    if host_frame.message_type != MessageType::HostHello || host_frame.request_id != 0 {
        return Err("expected HOST_HELLO with request id 0".into());
    }
    let host_hello = HostHello::decode(&host_frame.payload)?;
    if host_hello.engine != "mozc" || host_hello.kind != EngineKind::Keyboard {
        return Err("host identity does not match mozc".into());
    }

    let mut engine = MozcEngine::new(host_hello.config_dir);

    loop {
        let frame = match read_frame(&mut channel) {
            Ok(f) => f,
            Err(typio_engine_protocol::ProtocolError::Io(_)) => break,
            Err(err) => return Err(err.into()),
        };
        if frame.message_type != MessageType::Request || frame.request_id == 0 {
            continue;
        }
        let request = match Request::decode(&frame.payload) {
            Ok(req) => req,
            Err(err) => {
                let _ = write_frame(
                    &mut channel,
                    &Frame::new(
                        MessageType::Error,
                        frame.request_id,
                        format!("malformed request: {err}").into_bytes(),
                    ),
                );
                continue;
            }
        };

        if request == Request::Shutdown {
            engine.shutdown_all_sessions();
            let _ = write_frame(
                &mut channel,
                &Frame::new(
                    MessageType::Response,
                    frame.request_id,
                    Reply {
                        records: vec![ReplyRecord::Ok],
                    }
                    .encode(),
                ),
            );
            break;
        }

        let records = match request {
            Request::Initialize | Request::Cancel(_) => vec![ReplyRecord::Ok],
            Request::Deactivate => {
                engine.shutdown_all_sessions();
                vec![ReplyRecord::Ok]
            }
            Request::ReloadConfig => {
                engine.reload_config();
                vec![ReplyRecord::Ok]
            }
            Request::Availability => {
                let state = if engine.client.is_available() {
                    Availability::Ready
                } else {
                    Availability::Failed
                };
                vec![ReplyRecord::Availability(state)]
            }
            Request::FocusIn(ctx) => engine.handle_focus_in(ctx),
            Request::FocusOut(ctx) => engine.handle_focus_out(ctx),
            Request::Reset(ctx) => engine.handle_reset(ctx),
            Request::ProcessKey(event) => engine.handle_process_key(&event),
            Request::CommitCandidate { context_id, index } => {
                engine.handle_commit_candidate(context_id, index)
            }
            Request::ListModes => ALL_MODES
                .iter()
                .map(|&m| ReplyRecord::Mode(mode_to_wire(m, m == CompositionMode::Hiragana)))
                .collect(),
            Request::GetActiveMode(ctx) => engine.handle_get_active_mode(ctx),
            Request::SetActiveMode {
                context_id,
                mode_id,
            } => engine.handle_set_active_mode(context_id, mode_id.as_deref()),
            Request::ListCommands => vec![ReplyRecord::Command(Command {
                id: "reset_sessions".to_string(),
                label: "Reset Mozc Sessions".to_string(),
            })],
            Request::InvokeCommand(id) => match id.as_str() {
                "reset_sessions" => {
                    engine.shutdown_all_sessions();
                    vec![ReplyRecord::Ok]
                }
                _ => vec![ReplyRecord::Error(format!(
                    "NOT_FOUND\tunknown command '{id}'"
                ))],
            },
            Request::ProcessAudio(_) => vec![ReplyRecord::Error("NOT_SUPPORTED".to_string())],
            Request::Shutdown => unreachable!(),
        };

        write_frame(
            &mut channel,
            &Frame::new(
                MessageType::Response,
                frame.request_id,
                Reply { records }.encode(),
            ),
        )?;
    }

    engine.shutdown_all_sessions();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press_key(context_id: u64, keysym: u32) -> KeyEvent {
        KeyEvent {
            context_id,
            state: KeyState::Press,
            keycode: 0,
            keysym,
            modifiers: 0,
            unicode: if (0x20..=0x7e).contains(&keysym) {
                keysym
            } else {
                0
            },
            time: 0,
            is_repeat: false,
            base_keysym: keysym,
        }
    }

    #[test]
    fn maps_special_and_ascii_keys() {
        let space = build_mozc_key_event(&press_key(1, 0x20)).unwrap();
        assert_eq!(space.special_key, Some(SpecialKey::Space));
        assert_eq!(space.key_code, None);

        let a = build_mozc_key_event(&press_key(1, b'a' as u32)).unwrap();
        assert_eq!(a.key_code, Some(b'a' as u32));
        assert_eq!(a.special_key, None);

        let henkan = build_mozc_key_event(&press_key(1, 0xff23)).unwrap();
        assert_eq!(henkan.special_key, Some(SpecialKey::Henkan));
    }

    #[test]
    fn live_mozc_server_converts_nihon_to_kanji() {
        if !Path::new(DEFAULT_SERVER_PATH).is_file() {
            return;
        }
        let mut engine = MozcEngine::new(String::new());
        assert!(engine.client.is_available());

        for ch in "nihon".bytes() {
            let records = engine.handle_process_key(&press_key(1, u32::from(ch)));
            assert!(
                records
                    .iter()
                    .any(|r| matches!(r, ReplyRecord::KeyResult(KeyResult::Handled))),
                "expected key '{}' to be handled",
                ch as char
            );
        }

        // Press Space to trigger kanji conversion.
        let space_records = engine.handle_process_key(&press_key(1, 0x20));
        let comp = space_records
            .iter()
            .find_map(|r| match r {
                ReplyRecord::Composition(c) => Some(c),
                _ => None,
            })
            .expect("expected composition after Space");
        let preedit_text: String = comp.segments.iter().map(|s| s.text.as_str()).collect();
        assert!(
            preedit_text.contains("日本")
                || comp.candidates.iter().any(|c| c.text.contains("日本")),
            "expected '日本' in preedit ({preedit_text:?}) or candidates ({:?})",
            comp.candidates
        );

        // Press Enter to commit.
        let enter_records = engine.handle_process_key(&press_key(1, 0xff0d));
        let committed = enter_records.iter().find_map(|r| match r {
            ReplyRecord::Commit(text) => Some(text.as_str()),
            _ => None,
        });
        assert!(
            committed.is_some_and(|t| !t.is_empty()),
            "expected committed text on Enter, got {enter_records:?}"
        );

        engine.shutdown_all_sessions();
    }
}
