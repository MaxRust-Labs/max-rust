pub mod input;
pub mod ui;

use std::io::{self, Stdout};
use std::time::{Duration, Instant};

use crossterm::event::{
    DisableMouseCapture, EnableMouseCapture, Event, EventStream, KeyCode, KeyEvent, KeyEventKind,
    KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use crossterm::execute;
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use futures_util::StreamExt;
use max_client::{ConnectionState, MaxClient, SendMessageBuilder, Update};
use max_core::{Clock, SystemClock};
use max_proto::payload::Message;
use ratatui::backend::CrosstermBackend;
use ratatui::Terminal;
use tokio::sync::mpsc;

use crate::state::AppState;
use crate::tui::input::TextInput;
use crate::tui::ui::UiLayout;

const HISTORY_PAGE_SIZE: i32 = 40;
const TYPING_THROTTLE: Duration = Duration::from_secs(4);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    Chats,
    Input,
    Messages,
}

impl Focus {
    fn next(self) -> Self {
        match self {
            Self::Chats => Self::Input,
            Self::Input => Self::Messages,
            Self::Messages => Self::Chats,
        }
    }

    fn prev(self) -> Self {
        match self {
            Self::Chats => Self::Messages,
            Self::Input => Self::Chats,
            Self::Messages => Self::Input,
        }
    }
}

#[derive(Debug, Clone)]
pub enum ComposerMode {
    Normal,
    Reply { message: Box<Message> },
    Edit { chat_id: i64, message_id: i64 },
    ConfirmDelete { chat_id: i64, message_id: i64 },
}

#[derive(Debug, Clone, Copy)]
pub struct TuiOptions {
    pub mouse: bool,
    pub send_typing: bool,
}

enum UiFeedback {
    Notice(String),
    HistoryFinished,
    DataUpdated,
}

pub struct TuiApp {
    pub state: AppState,
    pub focus: Focus,
    pub selected_chat_id: Option<i64>,
    pub chat_scroll: usize,
    pub selected_msg_idx: Option<usize>,
    pub msg_scroll_from_bottom: usize,
    pub composer: TextInput,
    pub composer_mode: ComposerMode,
    pub search_mode: bool,
    pub search_input: TextInput,
    pub layout: UiLayout,
    pub options: TuiOptions,
    pub should_quit: bool,
    last_typing_sent: Option<(i64, Instant)>,
    clock: SystemClock,
    client: MaxClient,
    fb_tx: mpsc::UnboundedSender<UiFeedback>,
}

impl TuiApp {
    fn new(
        client: MaxClient,
        options: TuiOptions,
        fb_tx: mpsc::UnboundedSender<UiFeedback>,
    ) -> Self {
        let state = AppState::new(
            client.host().to_owned(),
            client.cache().clone(),
            client.connection_state(),
        );
        Self {
            state,
            focus: Focus::Chats,
            selected_chat_id: None,
            chat_scroll: 0,
            selected_msg_idx: None,
            msg_scroll_from_bottom: 0,
            composer: TextInput::new(),
            composer_mode: ComposerMode::Normal,
            search_mode: false,
            search_input: TextInput::new(),
            layout: UiLayout::default(),
            options,
            should_quit: false,
            last_typing_sent: None,
            clock: SystemClock,
            client,
            fb_tx,
        }
    }

    pub fn visible_chat_ids(&self) -> Vec<i64> {
        self.state
            .cache
            .read()
            .unwrap()
            .sorted_chat_ids(self.search_input.as_str())
    }

    fn ensure_chat_selection(&mut self) {
        let visible = self.visible_chat_ids();
        if visible.is_empty() {
            self.selected_chat_id = None;
            return;
        }
        let still_visible = self
            .selected_chat_id
            .map(|id| visible.contains(&id))
            .unwrap_or(false);
        if !still_visible {
            let first = visible[0];
            self.select_chat(first);
        }
    }

    fn select_chat(&mut self, chat_id: i64) {
        let changed = self.selected_chat_id != Some(chat_id);
        self.selected_chat_id = Some(chat_id);
        if changed {
            self.msg_scroll_from_bottom = 0;
            self.selected_msg_idx = self
                .state
                .cache
                .read()
                .unwrap()
                .messages
                .get(&chat_id)
                .and_then(|v| v.len().checked_sub(1));
            if !matches!(self.composer_mode, ComposerMode::Normal) {
                self.composer_mode = ComposerMode::Normal;
            }
        }
        self.ensure_initial_history(chat_id);
    }

    fn spawn_load_history(&self, chat_id: i64, from_ms: i64) {
        let client = self.client.clone();
        let fb_tx = self.fb_tx.clone();
        tokio::spawn(async move {
            match client
                .messages()
                .history(chat_id, from_ms, HISTORY_PAGE_SIZE, 0)
                .await
            {
                Ok(_) => {
                    let _ = client.contacts().resolve_missing_from_cache().await;
                    let _ = fb_tx.send(UiFeedback::HistoryFinished);
                }
                Err(err) => {
                    client
                        .cache()
                        .write()
                        .unwrap()
                        .history_loading
                        .remove(&chat_id);
                    let _ = fb_tx.send(UiFeedback::Notice(format!(
                        "Ошибка загрузки истории: {err}"
                    )));
                }
            }
        });
    }

    fn ensure_initial_history(&mut self, chat_id: i64) {
        {
            let mut cache = self.state.cache.write().unwrap();
            if cache.history_loaded.contains(&chat_id) || cache.history_loading.contains(&chat_id) {
                return;
            }
            cache.history_loading.insert(chat_id);
        }
        let from_ms = self.clock.now_millis();
        self.spawn_load_history(chat_id, from_ms);
    }

    fn load_older_history(&mut self, now: Instant) {
        let Some(chat_id) = self.selected_chat_id else {
            return;
        };
        let from_ms = {
            let mut cache = self.state.cache.write().unwrap();
            if cache.history_loading.contains(&chat_id) {
                return;
            }
            if cache.history_exhausted.contains(&chat_id) {
                drop(cache);
                self.state.set_notice("Достигнуто начало истории чата", now);
                return;
            }
            let oldest = cache
                .oldest_message_time(chat_id)
                .unwrap_or_else(|| self.clock.now_millis());
            cache.history_loading.insert(chat_id);
            oldest
        };
        self.state
            .set_notice("Загрузка более старых сообщений...", now);
        self.spawn_load_history(chat_id, from_ms);
    }

    fn mark_active_chat_read(&mut self, now: Instant) {
        let Some(chat_id) = self.selected_chat_id else {
            return;
        };
        let (mark_ms, message_id) = {
            let cache = self.state.cache.read().unwrap();
            match cache.latest_confirmed_message(chat_id) {
                Some(msg) => (msg.time, (msg.id != 0).then_some(msg.id)),
                None => (self.clock.now_millis(), None),
            }
        };
        let client = self.client.clone();
        let fb_tx = self.fb_tx.clone();
        tokio::spawn(async move {
            match client
                .messages()
                .mark_read(chat_id, mark_ms, message_id)
                .await
            {
                Ok(_) => {
                    let _ = fb_tx.send(UiFeedback::Notice("Чат отмечен прочитанным".into()));
                }
                Err(err) => {
                    let _ = fb_tx.send(UiFeedback::Notice(format!("Ошибка прочтения: {err}")));
                }
            }
        });
        self.state.set_notice("Отправляем отметку прочтения...", now);
    }

    fn selected_message(&self) -> Option<Message> {
        let chat_id = self.selected_chat_id?;
        let cache = self.state.cache.read().unwrap();
        let list = cache.messages.get(&chat_id)?;
        let idx = self
            .selected_msg_idx
            .unwrap_or_else(|| list.len().saturating_sub(1));
        list.get(idx).map(|cm| cm.msg.clone())
    }

    fn toggle_thumbs_up_reaction(&mut self, now: Instant) {
        let Some(chat_id) = self.selected_chat_id else {
            return;
        };
        let Some(msg) = self.selected_message() else {
            self.state.set_notice("Нет выбранного сообщения", now);
            return;
        };
        if msg.id == 0 {
            self.state
                .set_notice("Сообщение ещё не подтверждено сервером", now);
            return;
        }
        let has_thumbs_up = msg
            .reaction_info
            .as_ref()
            .and_then(|r| r.your_reaction.as_ref())
            .map(|r| r.id == "👍")
            .unwrap_or(false);
        let client = self.client.clone();
        let fb_tx = self.fb_tx.clone();
        let msg_id = msg.id;
        tokio::spawn(async move {
            let res = if has_thumbs_up {
                client.messages().cancel_reaction(chat_id, msg_id).await
            } else {
                client.messages().react(chat_id, msg_id, "👍").await
            };
            match res {
                Ok(_) => {
                    let notice = if has_thumbs_up {
                        "Реакция 👍 снята"
                    } else {
                        "Реакция 👍 поставлена"
                    };
                    let _ = fb_tx.send(UiFeedback::Notice(notice.to_owned()));
                }
                Err(err) => {
                    let _ = fb_tx.send(UiFeedback::Notice(format!("Ошибка реакции: {err}")));
                }
            }
        });
    }

    fn start_reply(&mut self, now: Instant) {
        let Some(msg) = self.selected_message() else {
            self.state.set_notice("Нет сообщения для ответа", now);
            return;
        };
        if msg.id == 0 {
            self.state
                .set_notice("Дождитесь отправки сообщения перед ответом", now);
            return;
        }
        self.composer_mode = ComposerMode::Reply {
            message: Box::new(msg),
        };
        self.focus = Focus::Input;
    }

    fn start_edit(&mut self, now: Instant) {
        let Some(chat_id) = self.selected_chat_id else {
            return;
        };
        let Some(msg) = self.selected_message() else {
            return;
        };
        if msg.id == 0 {
            self.state
                .set_notice("Сообщение ещё не подтверждено сервером", now);
            return;
        }
        let my_id = self.state.cache.read().unwrap().my_id;
        if msg.sender != my_id {
            self.state
                .set_notice("Можно редактировать только свои сообщения", now);
            return;
        }
        self.composer.set_text(msg.text);
        self.composer_mode = ComposerMode::Edit {
            chat_id,
            message_id: msg.id,
        };
        self.focus = Focus::Input;
    }

    fn start_delete(&mut self, now: Instant) {
        let Some(chat_id) = self.selected_chat_id else {
            return;
        };
        let Some(msg) = self.selected_message() else {
            return;
        };
        if msg.id == 0 {
            self.state
                .set_notice("Сообщение ещё не подтверждено сервером", now);
            return;
        }
        self.composer_mode = ComposerMode::ConfirmDelete {
            chat_id,
            message_id: msg.id,
        };
    }

    fn submit_composer(&mut self, now: Instant) {
        let Some(chat_id) = self.selected_chat_id else {
            return;
        };
        let text = self.composer.take();
        let text = text.trim().to_owned();
        if text.is_empty() {
            return;
        }

        let mode = std::mem::replace(&mut self.composer_mode, ComposerMode::Normal);
        let client = self.client.clone();
        let fb_tx = self.fb_tx.clone();

        match mode {
            ComposerMode::Edit {
                chat_id: edit_chat_id,
                message_id,
            } => {
                tokio::spawn(async move {
                    match client.messages().edit(edit_chat_id, message_id, text).await {
                        Ok(_) => {
                            let _ = fb_tx.send(UiFeedback::Notice(
                                "Сообщение отредактировано".to_owned(),
                            ));
                        }
                        Err(err) => {
                            let _ = fb_tx.send(UiFeedback::Notice(format!(
                                "Ошибка редактирования: {err}"
                            )));
                        }
                    }
                });
            }
            ComposerMode::Reply { message } => {
                let now_ms = self.clock.now_millis();
                let reply_id = message.id;
                let cid = {
                    let mut cache = self.state.cache.write().unwrap();
                    let cid = cache.next_cid(now_ms);
                    cache.add_optimistic_message(
                        chat_id,
                        cid,
                        text.clone(),
                        now_ms,
                        Some(*message),
                    );
                    cid
                };
                self.msg_scroll_from_bottom = 0;
                self.select_latest_message();
                tokio::spawn(async move {
                    let builder = SendMessageBuilder::new(chat_id)
                        .cid(cid)
                        .text(text)
                        .reply_to(reply_id);
                    if let Err(err) = client.messages().send(builder).await {
                        let _ = fb_tx.send(UiFeedback::Notice(format!("Ошибка отправки: {err}")));
                    } else {
                        let _ = fb_tx.send(UiFeedback::DataUpdated);
                    }
                });
            }
            ComposerMode::Normal | ComposerMode::ConfirmDelete { .. } => {
                let now_ms = self.clock.now_millis();
                let cid = {
                    let mut cache = self.state.cache.write().unwrap();
                    let cid = cache.next_cid(now_ms);
                    cache.add_optimistic_message(chat_id, cid, text.clone(), now_ms, None);
                    cid
                };
                self.msg_scroll_from_bottom = 0;
                self.select_latest_message();
                tokio::spawn(async move {
                    let builder = SendMessageBuilder::new(chat_id).cid(cid).text(text);
                    if let Err(err) = client.messages().send(builder).await {
                        let _ = fb_tx.send(UiFeedback::Notice(format!("Ошибка отправки: {err}")));
                    } else {
                        let _ = fb_tx.send(UiFeedback::DataUpdated);
                    }
                });
            }
        }
        self.last_typing_sent = None;
        let _ = now;
    }

    fn select_latest_message(&mut self) {
        if let Some(chat_id) = self.selected_chat_id {
            self.selected_msg_idx = self
                .state
                .cache
                .read()
                .unwrap()
                .messages
                .get(&chat_id)
                .and_then(|v| v.len().checked_sub(1));
        }
    }

    fn maybe_send_typing(&mut self, now: Instant) {
        if !self.options.send_typing || matches!(self.composer_mode, ComposerMode::Edit { .. }) {
            return;
        }
        let Some(chat_id) = self.selected_chat_id else {
            return;
        };
        if chat_id == 0 {
            return;
        }
        if let Some((last_chat, last_at)) = self.last_typing_sent {
            if last_chat == chat_id && now.duration_since(last_at) < TYPING_THROTTLE {
                return;
            }
        }
        self.last_typing_sent = Some((chat_id, now));
        let client = self.client.clone();
        tokio::spawn(async move {
            let _ = client.messages().typing(chat_id).await;
        });
    }

    fn clamp_selected_message(&mut self, prev_msg_count: usize) {
        self.ensure_chat_selection();
        if let Some(chat_id) = self.selected_chat_id {
            let new_count = self
                .state
                .cache
                .read()
                .unwrap()
                .messages
                .get(&chat_id)
                .map(Vec::len)
                .unwrap_or(0);
            if new_count == 0 {
                self.selected_msg_idx = None;
            } else if self.selected_msg_idx.is_none()
                || (self.msg_scroll_from_bottom == 0 && new_count > prev_msg_count)
            {
                self.selected_msg_idx = Some(new_count - 1);
            } else if let Some(idx) = self.selected_msg_idx {
                self.selected_msg_idx = Some(idx.min(new_count - 1));
            }
        }
    }

    fn handle_update(&mut self, update: Update, now: Instant) {
        let prev_msg_count = self
            .selected_chat_id
            .and_then(|id| {
                self.state
                    .cache
                    .read()
                    .unwrap()
                    .messages
                    .get(&id)
                    .map(Vec::len)
            })
            .unwrap_or(0);

        match &update {
            Update::ConnectionState(conn) => {
                self.state.connection = conn.clone();
                if let ConnectionState::Reconnecting { delay, reason } = conn {
                    self.state.set_notice(
                        format!("Переподключение через {}с: {reason}", delay.as_secs()),
                        now,
                    );
                }
            }
            Update::LoggedIn(_) => {
                self.state.connection = ConnectionState::Connected;
                self.spawn_resolve_contacts_and_presence();
            }
            Update::NewMessage(_) | Update::ChatUpdated(_) => {
                if !self
                    .state
                    .cache
                    .read()
                    .unwrap()
                    .pending_contact_ids
                    .is_empty()
                {
                    let client = self.client.clone();
                    let fb_tx = self.fb_tx.clone();
                    tokio::spawn(async move {
                        if client
                            .contacts()
                            .resolve_missing_from_cache()
                            .await
                            .is_ok()
                        {
                            let _ = fb_tx.send(UiFeedback::DataUpdated);
                        }
                    });
                }
            }
            Update::SessionExpired => {
                self.state
                    .set_notice("Токен сессии истёк; выполните max-cli auth", now);
            }
            Update::Error { error, .. } => {
                self.state.set_notice(error.clone(), now);
            }
            _ => {}
        }

        self.clamp_selected_message(prev_msg_count);
    }

    fn spawn_resolve_contacts_and_presence(&self) {
        let client = self.client.clone();
        let fb_tx = self.fb_tx.clone();
        tokio::spawn(async move {
            let _ = client.contacts().resolve_missing_from_cache().await;
            let _ = client.contacts().presence(Vec::new()).await;
            let _ = fb_tx.send(UiFeedback::DataUpdated);
        });
    }

    fn handle_feedback(&mut self, fb: UiFeedback, now: Instant) {
        let prev_msg_count = self
            .selected_chat_id
            .and_then(|id| {
                self.state
                    .cache
                    .read()
                    .unwrap()
                    .messages
                    .get(&id)
                    .map(Vec::len)
            })
            .unwrap_or(0);
        match fb {
            UiFeedback::Notice(msg) => self.state.set_notice(msg, now),
            UiFeedback::HistoryFinished | UiFeedback::DataUpdated => {}
        }
        self.clamp_selected_message(prev_msg_count);
    }

    fn handle_key(&mut self, key: KeyEvent, now: Instant) {
        if key.kind == KeyEventKind::Release {
            return;
        }

        if key.code == KeyCode::F(5) {
            self.client.reconnect();
            self.state.set_notice("Переподключение...", now);
            return;
        }
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            match key.code {
                KeyCode::Char('q' | 'Q' | 'й' | 'Й' | 'c' | 'C' | 'с' | 'С') => {
                    self.should_quit = true;
                    return;
                }
                KeyCode::Char('u' | 'U' | 'г' | 'Г') => {
                    self.load_older_history(now);
                    return;
                }
                KeyCode::Char('r' | 'R' | 'к' | 'К') => {
                    self.start_reply(now);
                    return;
                }
                _ => {}
            }
        }

        if let ComposerMode::ConfirmDelete {
            chat_id,
            message_id,
        } = self.composer_mode
        {
            match key.code {
                KeyCode::Enter | KeyCode::Char('y' | 'Y' | 'н' | 'Н') => {
                    self.composer_mode = ComposerMode::Normal;
                    let client = self.client.clone();
                    let fb_tx = self.fb_tx.clone();
                    tokio::spawn(async move {
                        match client.messages().delete(chat_id, vec![message_id], false).await {
                            Ok(_) => {
                                let _ = fb_tx.send(UiFeedback::Notice("Сообщение удалено".into()));
                            }
                            Err(err) => {
                                let _ = fb_tx
                                    .send(UiFeedback::Notice(format!("Ошибка удаления: {err}")));
                            }
                        }
                    });
                }
                KeyCode::Char('m' | 'M' | 'ь' | 'Ь') => {
                    self.composer_mode = ComposerMode::Normal;
                    let client = self.client.clone();
                    let fb_tx = self.fb_tx.clone();
                    tokio::spawn(async move {
                        match client.messages().delete(chat_id, vec![message_id], true).await {
                            Ok(_) => {
                                let _ = fb_tx
                                    .send(UiFeedback::Notice("Сообщение удалено у вас".into()));
                            }
                            Err(err) => {
                                let _ = fb_tx
                                    .send(UiFeedback::Notice(format!("Ошибка удаления: {err}")));
                            }
                        }
                    });
                }
                KeyCode::Esc | KeyCode::Char('n' | 'N' | 'т' | 'Т') => {
                    self.composer_mode = ComposerMode::Normal;
                    self.state.set_notice("Удаление отменено", now);
                }
                _ => {}
            }
            return;
        }

        if self.search_mode {
            match key.code {
                KeyCode::Esc => {
                    self.search_mode = false;
                    self.search_input.clear();
                    self.ensure_chat_selection();
                }
                KeyCode::Enter => {
                    self.search_mode = false;
                    self.ensure_chat_selection();
                    if self.selected_chat_id.is_some() {
                        self.focus = Focus::Input;
                    }
                }
                KeyCode::Backspace => {
                    self.search_input.backspace();
                    self.ensure_chat_selection();
                }
                KeyCode::Delete => {
                    self.search_input.delete();
                    self.ensure_chat_selection();
                }
                KeyCode::Left => self.search_input.move_left(),
                KeyCode::Right => self.search_input.move_right(),
                KeyCode::Home => self.search_input.move_home(),
                KeyCode::End => self.search_input.move_end(),
                KeyCode::Down => {
                    self.search_mode = false;
                    self.focus = Focus::Chats;
                    self.move_chat_selection(1);
                }
                KeyCode::Char(ch) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                    self.search_input.insert_char(ch);
                    self.ensure_chat_selection();
                }
                _ => {}
            }
            return;
        }

        match key.code {
            KeyCode::Tab => {
                self.focus = self.focus.next();
                if self.focus == Focus::Messages && self.selected_msg_idx.is_none() {
                    self.select_latest_message();
                }
                return;
            }
            KeyCode::BackTab => {
                self.focus = self.focus.prev();
                if self.focus == Focus::Messages && self.selected_msg_idx.is_none() {
                    self.select_latest_message();
                }
                return;
            }
            _ => {}
        }

        match self.focus {
            Focus::Chats => self.handle_chats_key(key, now),
            Focus::Input => self.handle_input_key(key, now),
            Focus::Messages => self.handle_messages_key(key, now),
        }
    }

    fn handle_chats_key(&mut self, key: KeyEvent, now: Instant) {
        match key.code {
            KeyCode::Up => self.move_chat_selection(-1),
            KeyCode::Down => self.move_chat_selection(1),
            KeyCode::PageUp => self.move_chat_selection(-8),
            KeyCode::PageDown => self.move_chat_selection(8),
            KeyCode::Home => {
                if let Some(&first) = self.visible_chat_ids().first() {
                    self.select_chat(first);
                }
            }
            KeyCode::End => {
                if let Some(&last) = self.visible_chat_ids().last() {
                    self.select_chat(last);
                }
            }
            KeyCode::Enter => {
                if let Some(id) = self.selected_chat_id {
                    self.select_chat(id);
                    self.focus = Focus::Input;
                }
            }
            KeyCode::Char('/' | '.') if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                if key.code == KeyCode::Char('/') {
                    self.search_mode = true;
                }
            }
            KeyCode::Esc => {
                if !self.search_input.is_empty() {
                    self.search_input.clear();
                    self.ensure_chat_selection();
                }
            }
            KeyCode::Char('m' | 'M' | 'ь' | 'Ь') => {
                self.mark_active_chat_read(now);
            }
            _ => {}
        }
    }

    fn handle_input_key(&mut self, key: KeyEvent, now: Instant) {
        match key.code {
            KeyCode::Enter => {
                if key.modifiers.contains(KeyModifiers::ALT)
                    || key.modifiers.contains(KeyModifiers::SHIFT)
                {
                    self.composer.insert_newline();
                } else {
                    self.submit_composer(now);
                }
            }
            KeyCode::Char('j') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.composer.insert_newline();
            }
            KeyCode::Esc => {
                if !matches!(self.composer_mode, ComposerMode::Normal) {
                    if matches!(self.composer_mode, ComposerMode::Edit { .. }) {
                        self.composer.clear();
                    }
                    self.composer_mode = ComposerMode::Normal;
                } else {
                    self.focus = Focus::Chats;
                }
            }
            KeyCode::Backspace => {
                self.composer.backspace();
            }
            KeyCode::Delete => {
                self.composer.delete();
            }
            KeyCode::Left => self.composer.move_left(),
            KeyCode::Right => self.composer.move_right(),
            KeyCode::Home => self.composer.move_home(),
            KeyCode::End => self.composer.move_end(),
            KeyCode::PageUp => {
                self.msg_scroll_from_bottom = self.msg_scroll_from_bottom.saturating_add(6);
            }
            KeyCode::PageDown => {
                self.msg_scroll_from_bottom = self.msg_scroll_from_bottom.saturating_sub(6);
            }
            KeyCode::Char(ch) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.composer.insert_char(ch);
                self.maybe_send_typing(now);
            }
            _ => {}
        }
    }

    fn handle_messages_key(&mut self, key: KeyEvent, now: Instant) {
        match key.code {
            KeyCode::Up => self.move_message_selection(-1, now),
            KeyCode::Down => self.move_message_selection(1, now),
            KeyCode::PageUp => {
                if self.selected_msg_idx == Some(0) {
                    self.load_older_history(now);
                } else {
                    self.move_message_selection(-10, now);
                }
            }
            KeyCode::PageDown => self.move_message_selection(10, now),
            KeyCode::Home => {
                if self.selected_msg_idx == Some(0) {
                    self.load_older_history(now);
                } else if self.selected_chat_id.is_some() {
                    self.selected_msg_idx = Some(0);
                }
            }
            KeyCode::End => {
                self.msg_scroll_from_bottom = 0;
                self.select_latest_message();
            }
            KeyCode::Char('r' | 'R' | 'к' | 'К') => self.start_reply(now),
            KeyCode::Char('e' | 'E' | 'у' | 'У') => self.start_edit(now),
            KeyCode::Char('d' | 'D' | 'в' | 'В') => self.start_delete(now),
            KeyCode::Char('l' | 'L' | 'д' | 'Д') => self.toggle_thumbs_up_reaction(now),
            KeyCode::Char('m' | 'M' | 'ь' | 'Ь') => self.mark_active_chat_read(now),
            KeyCode::Enter | KeyCode::Char('i' | 'I' | 'ш' | 'Ш') => {
                self.focus = Focus::Input;
            }
            KeyCode::Esc => {
                self.focus = Focus::Chats;
            }
            _ => {}
        }
    }

    fn move_chat_selection(&mut self, delta: isize) {
        let visible = self.visible_chat_ids();
        if visible.is_empty() {
            return;
        }
        let current = self
            .selected_chat_id
            .and_then(|id| visible.iter().position(|&c| c == id))
            .unwrap_or(0);
        let next = (current as isize + delta).clamp(0, (visible.len() - 1) as isize) as usize;
        self.select_chat(visible[next]);
    }

    fn move_message_selection(&mut self, delta: isize, now: Instant) {
        let Some(chat_id) = self.selected_chat_id else {
            return;
        };
        let len = self
            .state
            .cache
            .read()
            .unwrap()
            .messages
            .get(&chat_id)
            .map(Vec::len)
            .unwrap_or(0);
        if len == 0 {
            return;
        }
        let current = self.selected_msg_idx.unwrap_or(len - 1);
        if delta < 0 && current == 0 {
            self.load_older_history(now);
            return;
        }
        let next = (current as isize + delta).clamp(0, (len - 1) as isize) as usize;
        self.selected_msg_idx = Some(next);
        if next == len - 1 {
            self.msg_scroll_from_bottom = 0;
        }
    }

    fn handle_mouse(&mut self, mouse: MouseEvent) {
        let col = mouse.column;
        let row = mouse.row;
        let in_rect = |r: ratatui::layout::Rect| {
            col >= r.x && col < r.x + r.width && row >= r.y && row < r.y + r.height
        };

        match mouse.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                if in_rect(self.layout.chat_list_inner) {
                    self.focus = Focus::Chats;
                    let rel_row = (row - self.layout.chat_list_inner.y) as usize;
                    let slot = rel_row / 2;
                    let idx = self.layout.chat_scroll_offset + slot;
                    let visible = self.visible_chat_ids();
                    if let Some(&chat_id) = visible.get(idx) {
                        self.select_chat(chat_id);
                    }
                } else if in_rect(self.layout.input_area) {
                    self.focus = Focus::Input;
                } else if in_rect(self.layout.messages_area) {
                    self.focus = Focus::Messages;
                    if self.selected_msg_idx.is_none() {
                        self.select_latest_message();
                    }
                }
            }
            MouseEventKind::ScrollUp => {
                if in_rect(self.layout.chat_list_inner) {
                    self.move_chat_selection(-1);
                } else if in_rect(self.layout.messages_area) {
                    self.msg_scroll_from_bottom = self.msg_scroll_from_bottom.saturating_add(3);
                }
            }
            MouseEventKind::ScrollDown => {
                if in_rect(self.layout.chat_list_inner) {
                    self.move_chat_selection(1);
                } else if in_rect(self.layout.messages_area) {
                    self.msg_scroll_from_bottom = self.msg_scroll_from_bottom.saturating_sub(3);
                }
            }
            _ => {}
        }
    }
}

struct TerminalGuard {
    terminal: Terminal<CrosstermBackend<Stdout>>,
    mouse_enabled: bool,
}

impl TerminalGuard {
    fn enter(mouse_enabled: bool) -> io::Result<Self> {
        enable_raw_mode()?;
        let mut stdout = io::stdout();
        execute!(stdout, EnterAlternateScreen)?;
        if mouse_enabled {
            execute!(stdout, EnableMouseCapture)?;
        }
        let backend = CrosstermBackend::new(stdout);
        let mut terminal = Terminal::new(backend)?;
        terminal.clear()?;
        Ok(Self {
            terminal,
            mouse_enabled,
        })
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let _ = disable_raw_mode();
        if self.mouse_enabled {
            let _ = execute!(self.terminal.backend_mut(), DisableMouseCapture);
        }
        let _ = execute!(self.terminal.backend_mut(), LeaveAlternateScreen);
        let _ = self.terminal.show_cursor();
    }
}

fn install_panic_hook(mouse_enabled: bool) {
    let prev_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = disable_raw_mode();
        let mut stdout = io::stdout();
        if mouse_enabled {
            let _ = execute!(stdout, DisableMouseCapture);
        }
        let _ = execute!(stdout, LeaveAlternateScreen);
        prev_hook(info);
    }));
}

/// Launch the interactive ratatui messenger loop powered by `MaxClient`.
pub async fn run_tui(
    client: MaxClient,
    options: TuiOptions,
) -> Result<(), Box<dyn std::error::Error>> {
    install_panic_hook(options.mouse);
    let mut guard = TerminalGuard::enter(options.mouse)?;

    let (fb_tx, mut fb_rx) = mpsc::unbounded_channel();
    let mut updates = client.subscribe();
    let mut app = TuiApp::new(client.clone(), options, fb_tx);
    app.ensure_chat_selection();
    app.spawn_resolve_contacts_and_presence();

    let mut term_events = EventStream::new();
    let mut tick = tokio::time::interval(Duration::from_millis(500));

    loop {
        let now = Instant::now();
        app.state.prune_expired(now);
        guard.terminal.draw(|frame| ui::render(frame, &mut app, now))?;

        if app.should_quit {
            break;
        }

        tokio::select! {
            res = updates.recv() => {
                match res {
                    Ok(update) => {
                        app.handle_update(update, Instant::now());
                        while let Ok(more) = updates.try_recv() {
                            app.handle_update(more, Instant::now());
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => {
                        app.state.set_notice("Сетевой поток остановлен", Instant::now());
                        break;
                    }
                }
            }
            maybe_fb = fb_rx.recv() => {
                if let Some(fb) = maybe_fb {
                    app.handle_feedback(fb, Instant::now());
                    while let Ok(more) = fb_rx.try_recv() {
                        app.handle_feedback(more, Instant::now());
                    }
                }
            }
            maybe_ev = term_events.next() => {
                match maybe_ev {
                    Some(Ok(Event::Key(key))) => {
                        app.handle_key(key, Instant::now());
                    }
                    Some(Ok(Event::Mouse(mouse))) if options.mouse => {
                        app.handle_mouse(mouse);
                    }
                    Some(Ok(Event::Resize(_, _))) => {}
                    Some(Err(_)) | None => break,
                    _ => {}
                }
            }
            _ = tick.tick() => {}
        }
    }

    drop(guard);
    client.shutdown().await;
    Ok(())
}
