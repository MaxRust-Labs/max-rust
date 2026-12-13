use std::time::Instant;

use chrono::{Datelike, Local, NaiveDate, TimeZone};
use max_core::{Clock, SystemClock};
use max_proto::payload::{Message, Presence};
use ratatui::layout::{Alignment, Constraint, Direction, Layout, Position, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Paragraph};
use ratatui::Frame;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::state::{AppState, CachedMessage, ClientCache, ConnectionState, SendStatus};
use crate::tui::{ComposerMode, Focus, TuiApp};

const COLOR_ACCENT: Color = Color::Rgb(90, 175, 255);
const COLOR_BORDER_INACTIVE: Color = Color::Rgb(75, 82, 99);
const COLOR_TEXT: Color = Color::Rgb(230, 234, 242);
const COLOR_MUTED: Color = Color::Rgb(135, 145, 165);
const COLOR_DIM: Color = Color::Rgb(95, 104, 122);
const COLOR_MY_NAME: Color = Color::Rgb(115, 215, 155);
const COLOR_OTHER_NAME: Color = Color::Rgb(125, 195, 255);
const COLOR_ATTACH: Color = Color::Rgb(245, 195, 105);
const COLOR_REPLY: Color = Color::Rgb(180, 145, 255);
const COLOR_ONLINE: Color = Color::Rgb(100, 215, 130);
const COLOR_WARN: Color = Color::Rgb(245, 200, 95);
const COLOR_ERR: Color = Color::Rgb(245, 105, 110);
const COLOR_SELECTED_BG: Color = Color::Rgb(34, 46, 66);
const COLOR_MSG_SELECTED_BG: Color = Color::Rgb(38, 44, 58);
const COLOR_HEADER_BG: Color = Color::Rgb(24, 28, 38);

/// Captured panel rectangles for mouse hit-testing (`--mouse`).
#[derive(Debug, Default, Clone, Copy)]
pub struct UiLayout {
    pub chat_list_inner: Rect,
    pub messages_area: Rect,
    pub input_area: Rect,
    pub chat_scroll_offset: usize,
}

pub fn render(frame: &mut Frame, app: &mut TuiApp, now: Instant) {
    let area = frame.area();
    if area.width < 20 || area.height < 8 {
        let p = Paragraph::new("Увеличьте размер окна терминала").alignment(Alignment::Center);
        frame.render_widget(p, area);
        return;
    }

    let root = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Min(6),
            Constraint::Length(1),
        ])
        .split(area);

    render_top_bar(frame, root[0], &app.state);

    let left_width = ((area.width as u32 * 30) / 100).clamp(26, 38) as u16;
    let body = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Length(left_width), Constraint::Min(24)])
        .split(root[1]);

    render_chat_list(frame, body[0], app);
    render_chat_pane(frame, body[1], app, now);
    render_footer(frame, root[2], app);
}

fn render_top_bar(frame: &mut Frame, area: Rect, state: &AppState) {
    let my_name = state.cache.read().unwrap().my_name.clone();
    let profile_label = if my_name.is_empty() {
        "MAX".to_owned()
    } else {
        format!("MAX · {my_name}")
    };

    let (conn_dot, conn_text, conn_color) = match &state.connection {
        ConnectionState::Connected => (
            "● ",
            format!("Подключено ({})", state.host),
            COLOR_ONLINE,
        ),
        ConnectionState::Connecting => (
            "◌ ",
            format!("Подключение ({})...", state.host),
            COLOR_WARN,
        ),
        ConnectionState::Reconnecting { delay, .. } => (
            "↻ ",
            format!("Переподключение ({}с)...", delay.as_secs()),
            COLOR_ERR,
        ),
        ConnectionState::Disconnected => (
            "○ ",
            format!("Отключено ({})", state.host),
            COLOR_ERR,
        ),
    };

    let left_text = format!(" {profile_label}");
    let right_text = format!("{conn_dot}{conn_text} ");
    let avail = area.width as usize;
    let left_w = UnicodeWidthStr::width(left_text.as_str());
    let right_w = UnicodeWidthStr::width(right_text.as_str());
    let pad = avail.saturating_sub(left_w + right_w);

    let line = Line::from(vec![
        Span::styled(
            left_text,
            Style::default()
                .fg(COLOR_ACCENT)
                .bg(COLOR_HEADER_BG)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(" ".repeat(pad), Style::default().bg(COLOR_HEADER_BG)),
        Span::styled(
            conn_dot,
            Style::default().fg(conn_color).bg(COLOR_HEADER_BG),
        ),
        Span::styled(
            format!("{conn_text} "),
            Style::default().fg(COLOR_TEXT).bg(COLOR_HEADER_BG),
        ),
    ]);
    frame.render_widget(Paragraph::new(line), area);
}

fn render_chat_list(frame: &mut Frame, area: Rect, app: &mut TuiApp) {
    let is_active = app.focus == Focus::Chats || app.search_mode;
    let border_color = if is_active {
        COLOR_ACCENT
    } else {
        COLOR_BORDER_INACTIVE
    };

    let chat_ids = app.visible_chat_ids();
    let title = if app.search_mode {
        format!(" Поиск: {} ", app.search_input.as_str())
    } else if !app.search_input.is_empty() {
        format!(
            " Чаты ({}) [/{}] ",
            chat_ids.len(),
            app.search_input.as_str()
        )
    } else {
        format!(" Чаты ({}) ", chat_ids.len())
    };

    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(border_color))
        .title(Span::styled(
            title,
            Style::default()
                .fg(if is_active { COLOR_ACCENT } else { COLOR_TEXT })
                .add_modifier(Modifier::BOLD),
        ));

    let inner = block.inner(area);
    frame.render_widget(block, area);

    app.layout.chat_list_inner = inner;
    if inner.height == 0 || inner.width == 0 {
        return;
    }

    let cache = app.state.cache.read().unwrap();

    if chat_ids.is_empty() {
        let empty_msg = if matches!(app.state.connection, ConnectionState::Connecting)
            && cache.chats.is_empty()
        {
            "Загрузка чатов..."
        } else if !app.search_input.is_empty() {
            "Ничего не найдено"
        } else {
            "Чатов пока нет"
        };
        let p = Paragraph::new(Line::from(Span::styled(
            empty_msg,
            Style::default().fg(COLOR_MUTED),
        )))
        .alignment(Alignment::Center);
        frame.render_widget(p, inner);
        return;
    }

    let visible_slots = (inner.height as usize / 2).max(1);
    let selected_idx = app
        .selected_chat_id
        .and_then(|id| chat_ids.iter().position(|&c| c == id))
        .unwrap_or(0);

    if selected_idx < app.chat_scroll {
        app.chat_scroll = selected_idx;
    } else if selected_idx >= app.chat_scroll + visible_slots {
        app.chat_scroll = selected_idx + 1 - visible_slots;
    }
    let max_scroll = chat_ids.len().saturating_sub(visible_slots);
    app.chat_scroll = app.chat_scroll.min(max_scroll);
    app.layout.chat_scroll_offset = app.chat_scroll;

    let width = inner.width as usize;
    let mut lines: Vec<Line<'static>> = Vec::with_capacity(visible_slots * 2);

    for (idx, &chat_id) in chat_ids
        .iter()
        .enumerate()
        .skip(app.chat_scroll)
        .take(visible_slots)
    {
        let is_selected = idx == selected_idx;
        let bg = if is_selected {
            COLOR_SELECTED_BG
        } else {
            Color::Reset
        };
        let chat = cache.chats.get(&chat_id);

        let marker = if is_selected { "▸ " } else { "  " };
        let icon = match chat {
            Some(c) if c.is_saved_messages(cache.my_id) => "★ ",
            Some(c) if c.chat_type == "CHAT" => "# ",
            Some(c) if c.chat_type == "CHANNEL" => "» ",
            _ => "",
        };

        let unread = chat.map(|c| c.new_messages).unwrap_or(0);
        let badge = if unread > 0 {
            format!("[{unread}] ")
        } else {
            String::new()
        };

        let time_str = chat
            .map(|c| format_short_time(c.sort_timestamp()))
            .unwrap_or_default();

        let title_raw = cache.chat_title(chat_id);
        let prefix_w = UnicodeWidthStr::width(marker)
            + UnicodeWidthStr::width(badge.as_str())
            + UnicodeWidthStr::width(icon);
        let time_w = UnicodeWidthStr::width(time_str.as_str());
        let title_budget = width.saturating_sub(prefix_w + time_w + 1);
        let title_fit = truncate_to_width(&title_raw, title_budget);
        let title_w = UnicodeWidthStr::width(title_fit.as_str());
        let gap = width.saturating_sub(prefix_w + title_w + time_w);

        let mut row1 = vec![Span::styled(
            marker.to_owned(),
            Style::default()
                .fg(COLOR_ACCENT)
                .bg(bg)
                .add_modifier(Modifier::BOLD),
        )];
        if !badge.is_empty() {
            row1.push(Span::styled(
                badge,
                Style::default()
                    .fg(COLOR_ACCENT)
                    .bg(bg)
                    .add_modifier(Modifier::BOLD),
            ));
        }
        if !icon.is_empty() {
            row1.push(Span::styled(
                icon.to_owned(),
                Style::default().fg(COLOR_WARN).bg(bg),
            ));
        }
        row1.push(Span::styled(
            title_fit,
            Style::default()
                .fg(COLOR_TEXT)
                .bg(bg)
                .add_modifier(if is_selected || unread > 0 {
                    Modifier::BOLD
                } else {
                    Modifier::empty()
                }),
        ));
        if gap > 0 {
            row1.push(Span::styled(" ".repeat(gap), Style::default().bg(bg)));
        }
        row1.push(Span::styled(
            time_str,
            Style::default().fg(COLOR_MUTED).bg(bg),
        ));
        lines.push(Line::from(row1));

        let preview_raw = chat
            .and_then(|c| c.last_message.as_ref())
            .map(Message::preview)
            .unwrap_or_default();
        let indent = "  ";
        let prev_budget = width.saturating_sub(2);
        let prev_fit = truncate_to_width(&preview_raw, prev_budget);
        let prev_w = UnicodeWidthStr::width(prev_fit.as_str());
        let tail_pad = prev_budget.saturating_sub(prev_w);
        lines.push(Line::from(vec![
            Span::styled(indent.to_owned(), Style::default().bg(bg)),
            Span::styled(prev_fit, Style::default().fg(COLOR_MUTED).bg(bg)),
            Span::styled(" ".repeat(tail_pad), Style::default().bg(bg)),
        ]));
    }

    frame.render_widget(Paragraph::new(lines), inner);

    if app.search_mode {
        let prefix_w = UnicodeWidthStr::width(" Поиск: ");
        let (_, col) = app.search_input.cursor_line_col();
        let cx = area.x + 1 + (prefix_w + col).min(area.width.saturating_sub(3) as usize) as u16;
        frame.set_cursor_position(Position::new(cx, area.y));
    }
}

fn render_chat_pane(frame: &mut Frame, area: Rect, app: &mut TuiApp, now: Instant) {
    let has_banner = !matches!(app.composer_mode, ComposerMode::Normal);
    let input_lines = app.composer.line_count().clamp(1, 4) as u16;
    let input_height = input_lines + 2;

    let mut constraints = vec![Constraint::Min(5)];
    if has_banner {
        constraints.push(Constraint::Length(1));
    }
    constraints.push(Constraint::Length(input_height));

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints(constraints)
        .split(area);

    let messages_area = chunks[0];
    let (banner_area, input_area) = if has_banner {
        (Some(chunks[1]), chunks[2])
    } else {
        (None, chunks[1])
    };

    app.layout.messages_area = messages_area;
    app.layout.input_area = input_area;

    render_messages_panel(frame, messages_area, app, now);
    if let Some(b_area) = banner_area {
        render_mode_banner(frame, b_area, app);
    }
    render_input_box(frame, input_area, app);
}

fn format_presence_label(presence: &Presence, now_ms: i64) -> Option<(String, bool)> {
    if presence.is_online(now_ms) {
        return Some(("в сети".to_owned(), true));
    }
    let seen_ms = presence.seen_ms();
    if seen_ms <= 0 {
        return None;
    }
    let dt = local_datetime(seen_ms)?;
    let today = Local::now().date_naive();
    let label = if dt.date_naive() == today {
        format!("был(а) в {}", dt.format("%H:%M"))
    } else {
        format!(
            "был(а) {} {}",
            dt.day(),
            ru_month_short(dt.month())
        )
    };
    Some((label, false))
}

fn render_messages_panel(frame: &mut Frame, area: Rect, app: &mut TuiApp, now: Instant) {
    let is_active = app.focus == Focus::Messages;
    let border_color = if is_active {
        COLOR_ACCENT
    } else {
        COLOR_BORDER_INACTIVE
    };

    let cache = app.state.cache.read().unwrap();
    let now_ms = SystemClock.now_millis();

    let (header_line, right_badge) = if let Some(chat_id) = app.selected_chat_id {
        let title = cache.chat_title(chat_id);
        let subtitle = cache.chat_subtitle(chat_id);
        let pres = cache
            .partner_presence(chat_id)
            .and_then(|p| format_presence_label(p, now_ms));

        let title_color = if is_active { COLOR_ACCENT } else { COLOR_TEXT };
        let mut title_spans = vec![Span::styled(
            format!(" {title}"),
            Style::default()
                .fg(title_color)
                .add_modifier(Modifier::BOLD),
        )];
        if let Some((label, online)) = pres {
            let p_color = if online { COLOR_ONLINE } else { COLOR_MUTED };
            title_spans.push(Span::styled(" · ", Style::default().fg(COLOR_DIM)));
            title_spans.push(Span::styled(format!("{label} "), Style::default().fg(p_color)));
        } else if !subtitle.is_empty() {
            title_spans.push(Span::styled(
                format!(" · {subtitle} "),
                Style::default().fg(COLOR_MUTED),
            ));
        } else {
            title_spans.push(Span::raw(" "));
        }
        let badge = if let Some(typing) = cache.typing_label(chat_id, now) {
            Some((format!(" [{typing}] "), COLOR_ONLINE))
        } else if cache.history_loading.contains(&chat_id) {
            Some((" [загрузка...] ".to_owned(), COLOR_WARN))
        } else {
            None
        };
        (Line::from(title_spans), badge)
    } else {
        (
            Line::from(Span::styled(
                " Выберите чат ",
                Style::default()
                    .fg(if is_active { COLOR_ACCENT } else { COLOR_TEXT })
                    .add_modifier(Modifier::BOLD),
            )),
            None,
        )
    };

    let mut block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(border_color))
        .title(header_line);

    if let Some((badge_text, badge_color)) = right_badge {
        block = block.title(
            Line::from(Span::styled(badge_text, Style::default().fg(badge_color)))
                .alignment(Alignment::Right),
        );
    }

    let inner = block.inner(area);
    frame.render_widget(block, area);

    if inner.width == 0 || inner.height == 0 {
        return;
    }

    let Some(chat_id) = app.selected_chat_id else {
        let hint = Paragraph::new(Line::from(Span::styled(
            "Выберите чат слева и нажмите Enter",
            Style::default().fg(COLOR_MUTED),
        )))
        .alignment(Alignment::Center);
        frame.render_widget(hint, inner);
        return;
    };

    let msgs = cache.messages.get(&chat_id).map(Vec::as_slice).unwrap_or(&[]);

    if msgs.is_empty() {
        let text = if cache.history_loading.contains(&chat_id) {
            "Загрузка истории сообщений..."
        } else {
            "Сообщений пока нет"
        };
        let p = Paragraph::new(Line::from(Span::styled(
            text,
            Style::default().fg(COLOR_MUTED),
        )))
        .alignment(Alignment::Center);
        frame.render_widget(p, inner);
        return;
    }

    let width = inner.width as usize;
    let mut rendered: Vec<Line<'static>> = Vec::new();
    let mut msg_ranges: Vec<(usize, usize)> = Vec::with_capacity(msgs.len());
    let mut last_date: Option<NaiveDate> = None;

    if cache.history_exhausted.contains(&chat_id) {
        rendered.push(
            Line::from(Span::styled(
                "── Начало истории ──",
                Style::default().fg(COLOR_DIM),
            ))
            .alignment(Alignment::Center),
        );
    }

    for (idx, cm) in msgs.iter().enumerate() {
        if let Some(dt) = local_datetime(cm.msg.time) {
            let date = dt.date_naive();
            if last_date != Some(date) {
                last_date = Some(date);
                rendered.push(date_divider_line(date, width));
            }
        }

        let start_line = rendered.len();
        let is_selected = is_active && app.selected_msg_idx == Some(idx);
        push_message_lines(&mut rendered, &cache, chat_id, cm, width, is_selected);
        let end_line = rendered.len();
        msg_ranges.push((start_line, end_line));
    }

    let total_lines = rendered.len();
    let viewport = inner.height as usize;

    let scroll_top = if total_lines <= viewport {
        app.msg_scroll_from_bottom = 0;
        0
    } else if is_active {
        if let Some(sel_idx) = app.selected_msg_idx.filter(|&i| i < msg_ranges.len()) {
            let (sel_start, sel_end) = msg_ranges[sel_idx];
            let max_top = total_lines.saturating_sub(viewport);
            let mut top = max_top.saturating_sub(app.msg_scroll_from_bottom);
            if sel_start < top {
                top = sel_start;
            } else if sel_end > top + viewport {
                top = sel_end.saturating_sub(viewport);
            }
            top = top.min(max_top);
            app.msg_scroll_from_bottom = max_top.saturating_sub(top);
            top
        } else {
            let max_top = total_lines.saturating_sub(viewport);
            app.msg_scroll_from_bottom = app.msg_scroll_from_bottom.min(max_top);
            max_top.saturating_sub(app.msg_scroll_from_bottom)
        }
    } else {
        let max_top = total_lines.saturating_sub(viewport);
        app.msg_scroll_from_bottom = app.msg_scroll_from_bottom.min(max_top);
        max_top.saturating_sub(app.msg_scroll_from_bottom)
    };

    let visible: Vec<Line<'static>> = rendered
        .into_iter()
        .skip(scroll_top)
        .take(viewport)
        .collect();
    frame.render_widget(Paragraph::new(visible), inner);
}

fn push_message_lines(
    out: &mut Vec<Line<'static>>,
    cache: &ClientCache,
    chat_id: i64,
    cm: &CachedMessage,
    width: usize,
    is_selected: bool,
) {
    let outgoing = cm.is_outgoing(cache.my_id);
    let right_align = outgoing && width >= 48;
    let bg = if is_selected {
        COLOR_MSG_SELECTED_BG
    } else {
        Color::Reset
    };

    let sender = cache.sender_label(cm.msg.sender);
    let time = format_hhmm(cm.msg.time);
    let edited_tag = if cm.msg.is_edited() { " (ред.)" } else { "" };

    let status_span = if outgoing {
        match &cm.status {
            SendStatus::Pending => Span::styled(" ⏳", Style::default().fg(COLOR_WARN).bg(bg)),
            SendStatus::Sent => {
                if cache.is_message_read(chat_id, cm) {
                    Span::styled(" ✓✓", Style::default().fg(COLOR_ACCENT).bg(bg))
                } else {
                    Span::styled(" ✓", Style::default().fg(COLOR_MUTED).bg(bg))
                }
            }
            SendStatus::Failed(_) => Span::styled(" ✗", Style::default().fg(COLOR_ERR).bg(bg)),
        }
    } else {
        Span::raw("")
    };

    let header_line = if right_align {
        let mut spans = vec![
            Span::styled(edited_tag.to_owned(), Style::default().fg(COLOR_DIM).bg(bg)),
            Span::styled(time, Style::default().fg(COLOR_MUTED).bg(bg)),
            status_span,
            Span::styled("  ", Style::default().bg(bg)),
            Span::styled(
                sender,
                Style::default()
                    .fg(COLOR_MY_NAME)
                    .bg(bg)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(" ", Style::default().bg(bg)),
        ];
        if is_selected {
            spans.push(Span::styled("◂", Style::default().fg(COLOR_ACCENT).bg(bg)));
        }
        Line::from(spans).alignment(Alignment::Right)
    } else {
        let prefix = if is_selected { "▸ " } else { " " };
        let name_color = if outgoing {
            COLOR_MY_NAME
        } else {
            COLOR_OTHER_NAME
        };
        Line::from(vec![
            Span::styled(prefix.to_owned(), Style::default().fg(COLOR_ACCENT).bg(bg)),
            Span::styled(
                sender,
                Style::default()
                    .fg(name_color)
                    .bg(bg)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled("  ", Style::default().bg(bg)),
            Span::styled(time, Style::default().fg(COLOR_MUTED).bg(bg)),
            Span::styled(edited_tag.to_owned(), Style::default().fg(COLOR_DIM).bg(bg)),
            status_span,
        ])
    };
    out.push(header_line);

    let max_body_width = if right_align {
        (width * 72 / 100).max(24).min(width.saturating_sub(4))
    } else {
        width.saturating_sub(3).max(12)
    };

    if let Some(link) = &cm.msg.link {
        let quote_prefix = if link.link_type == "FORWARD" {
            "╭─ ↪ "
        } else {
            "╭─ ↩ "
        };
        let quote_text = if let Some(linked) = &link.message {
            let author = cache.sender_label(linked.sender);
            let prev = linked.preview();
            format!("{quote_prefix}{author}: {prev}")
        } else {
            format!("{quote_prefix}сообщение")
        };
        let trimmed = truncate_to_width(&quote_text, max_body_width);
        let quote_line = if right_align {
            Line::from(vec![
                Span::styled(trimmed, Style::default().fg(COLOR_REPLY).bg(bg)),
                Span::styled(" ", Style::default().bg(bg)),
            ])
            .alignment(Alignment::Right)
        } else {
            Line::from(vec![
                Span::styled("  ", Style::default().bg(bg)),
                Span::styled(trimmed, Style::default().fg(COLOR_REPLY).bg(bg)),
            ])
        };
        out.push(quote_line);
    }

    if !cm.msg.attaches.is_empty() {
        let badges = cm
            .msg
            .attaches
            .iter()
            .map(|a| a.badge())
            .collect::<Vec<_>>()
            .join(" ");
        for wrapped in wrap_text(&badges, max_body_width) {
            let line = if right_align {
                Line::from(vec![
                    Span::styled(wrapped, Style::default().fg(COLOR_ATTACH).bg(bg)),
                    Span::styled(" ", Style::default().bg(bg)),
                ])
                .alignment(Alignment::Right)
            } else {
                Line::from(vec![
                    Span::styled("  ", Style::default().bg(bg)),
                    Span::styled(wrapped, Style::default().fg(COLOR_ATTACH).bg(bg)),
                ])
            };
            out.push(line);
        }
    }

    if cm.msg.is_removed() {
        let line = Line::from(Span::styled(
            "  [Сообщение удалено]",
            Style::default()
                .fg(COLOR_DIM)
                .bg(bg)
                .add_modifier(Modifier::ITALIC),
        ));
        out.push(line);
    } else if !cm.msg.text.is_empty() {
        for wrapped in wrap_text(&cm.msg.text, max_body_width) {
            let line = if right_align {
                Line::from(vec![
                    Span::styled(wrapped, Style::default().fg(COLOR_TEXT).bg(bg)),
                    Span::styled(" ", Style::default().bg(bg)),
                ])
                .alignment(Alignment::Right)
            } else {
                Line::from(vec![
                    Span::styled("  ", Style::default().bg(bg)),
                    Span::styled(wrapped, Style::default().fg(COLOR_TEXT).bg(bg)),
                ])
            };
            out.push(line);
        }
    }

    // Reactions line (e.g. 👍 2 · 🔥 1)
    if let Some(ri) = &cm.msg.reaction_info {
        if !ri.counters.is_empty() {
            let your_id = ri.your_reaction.as_ref().map(|r| r.id.as_str());
            let mut spans = Vec::new();
            if !right_align {
                spans.push(Span::styled("  ", Style::default().bg(bg)));
            }
            for (i, c) in ri.counters.iter().enumerate() {
                if i > 0 {
                    spans.push(Span::styled(" · ", Style::default().fg(COLOR_DIM).bg(bg)));
                }
                let is_mine = your_id == Some(c.reaction.id.as_str());
                let style = if is_mine {
                    Style::default()
                        .fg(COLOR_ACCENT)
                        .bg(bg)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default().fg(COLOR_MUTED).bg(bg)
                };
                spans.push(Span::styled(format!("{} {}", c.reaction.id, c.count), style));
            }
            if right_align {
                spans.push(Span::styled(" ", Style::default().bg(bg)));
                out.push(Line::from(spans).alignment(Alignment::Right));
            } else {
                out.push(Line::from(spans));
            }
        }
    }

    if let SendStatus::Failed(reason) = &cm.status {
        let err_line = format!("  Ошибка отправки: {reason}");
        out.push(Line::from(Span::styled(
            truncate_to_width(&err_line, width),
            Style::default().fg(COLOR_ERR).bg(bg),
        )));
    }

    out.push(Line::raw(""));
}

fn render_mode_banner(frame: &mut Frame, area: Rect, app: &TuiApp) {
    let width = area.width as usize;
    let line = match &app.composer_mode {
        ComposerMode::Normal => return,
        ComposerMode::Reply { message } => {
            let author = app.state.cache.read().unwrap().sender_label(message.sender);
            let preview = message.preview();
            let esc = " [Esc отмена]";
            let prefix = format!(" ↩ Ответ: {author} — «");
            let suffix = "»";
            let budget = width.saturating_sub(
                UnicodeWidthStr::width(prefix.as_str())
                    + UnicodeWidthStr::width(suffix)
                    + UnicodeWidthStr::width(esc),
            );
            let prev_fit = truncate_to_width(&preview, budget);
            Line::from(vec![
                Span::styled(
                    prefix,
                    Style::default()
                        .fg(COLOR_REPLY)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(prev_fit, Style::default().fg(COLOR_TEXT)),
                Span::styled(suffix, Style::default().fg(COLOR_REPLY)),
                Span::styled(esc, Style::default().fg(COLOR_MUTED)),
            ])
        }
        ComposerMode::Edit { .. } => Line::from(vec![
            Span::styled(
                " ✎ Редактирование сообщения ",
                Style::default()
                    .fg(COLOR_WARN)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                "[Enter сохранить · Esc отмена]",
                Style::default().fg(COLOR_MUTED),
            ),
        ]),
        ComposerMode::ConfirmDelete { .. } => Line::from(vec![
            Span::styled(
                " ✕ Удалить сообщение? ",
                Style::default()
                    .fg(COLOR_ERR)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                "[y/Enter: для всех · m: у себя · Esc: отмена]",
                Style::default().fg(COLOR_TEXT),
            ),
        ]),
    };
    frame.render_widget(Paragraph::new(line), area);
}

fn render_input_box(frame: &mut Frame, area: Rect, app: &TuiApp) {
    let is_active = app.focus == Focus::Input && !app.search_mode;
    let border_color = if is_active {
        COLOR_ACCENT
    } else {
        COLOR_BORDER_INACTIVE
    };

    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(border_color));

    let inner = block.inner(area);
    frame.render_widget(block, area);

    if inner.width == 0 || inner.height == 0 {
        return;
    }

    if app.composer.is_empty() {
        let placeholder = Line::from(vec![
            Span::styled("> ", Style::default().fg(COLOR_ACCENT)),
            Span::styled(
                "Введите сообщение...",
                Style::default().fg(COLOR_DIM),
            ),
        ]);
        frame.render_widget(Paragraph::new(placeholder), inner);
        if is_active {
            frame.set_cursor_position(Position::new(inner.x + 2, inner.y));
        }
        return;
    }

    let raw_lines: Vec<&str> = app.composer.as_str().split('\n').collect();
    let (cursor_line, cursor_col) = app.composer.cursor_line_col();
    let max_visible = inner.height as usize;
    let line_scroll = cursor_line.saturating_sub(max_visible.saturating_sub(1));

    let content_width = inner.width.saturating_sub(2) as usize;
    let horiz_scroll = if cursor_col >= content_width && content_width > 0 {
        cursor_col + 1 - content_width
    } else {
        0
    };

    let mut display_lines = Vec::new();
    for (idx, line_str) in raw_lines
        .iter()
        .enumerate()
        .skip(line_scroll)
        .take(max_visible)
    {
        let prefix = if idx == 0 { "> " } else { "  " };
        let visible_slice = if idx == cursor_line && horiz_scroll > 0 {
            slice_from_width(line_str, horiz_scroll, content_width)
        } else {
            truncate_to_width(line_str, content_width)
        };
        display_lines.push(Line::from(vec![
            Span::styled(prefix, Style::default().fg(COLOR_ACCENT)),
            Span::styled(visible_slice, Style::default().fg(COLOR_TEXT)),
        ]));
    }
    frame.render_widget(Paragraph::new(display_lines), inner);

    if is_active {
        let cy = inner.y + (cursor_line - line_scroll).min(max_visible.saturating_sub(1)) as u16;
        let cx = inner.x
            + 2
            + cursor_col
                .saturating_sub(horiz_scroll)
                .min(content_width) as u16;
        frame.set_cursor_position(Position::new(cx, cy));
    }
}

fn render_footer(frame: &mut Frame, area: Rect, app: &TuiApp) {
    let line = if let Some((notice, _)) = &app.state.status_notice {
        Line::from(Span::styled(
            format!(" {notice}"),
            Style::default()
                .fg(COLOR_WARN)
                .add_modifier(Modifier::BOLD),
        ))
    } else {
        let hint = match app.focus {
            Focus::Chats => {
                " Tab: панель │ ↑↓: выбор │ Enter: открыть │ /: поиск │ m: прочит. │ Ctrl+Q: выход"
            }
            Focus::Input => {
                " Tab: панель │ Enter: отпр. │ Alt+Enter: перенос │ Ctrl+U: старые │ Ctrl+R: ответ │ Esc: чаты │ Ctrl+Q: выход"
            }
            Focus::Messages => {
                " Tab: панель │ ↑↓: сообщ. │ PgUp: старые │ r/e/d: отв./ред./уд. │ l: 👍 │ m: проч. │ End: вниз │ Ctrl+Q: выход"
            }
        };
        Line::from(Span::styled(hint, Style::default().fg(COLOR_MUTED)))
    };
    frame.render_widget(Paragraph::new(line), area);
}

fn date_divider_line(date: NaiveDate, width: usize) -> Line<'static> {
    let today = Local::now().date_naive();
    let label = if date == today {
        format!("Сегодня, {} {}", date.day(), ru_month_short(date.month()))
    } else if today.signed_duration_since(date).num_days() == 1 {
        format!("Вчера, {} {}", date.day(), ru_month_short(date.month()))
    } else if date.year() == today.year() {
        format!("{} {}", date.day(), ru_month_short(date.month()))
    } else {
        format!(
            "{} {} {}",
            date.day(),
            ru_month_short(date.month()),
            date.year()
        )
    };
    let text = format!(" {label} ");
    let text_w = UnicodeWidthStr::width(text.as_str());
    let dashes = width.saturating_sub(text_w + 4) / 2;
    let bar = "─".repeat(dashes.min(20));
    Line::from(vec![
        Span::styled(bar.clone(), Style::default().fg(COLOR_DIM)),
        Span::styled(text, Style::default().fg(COLOR_MUTED)),
        Span::styled(bar, Style::default().fg(COLOR_DIM)),
    ])
    .alignment(Alignment::Center)
}

fn local_datetime(ts_ms: i64) -> Option<chrono::DateTime<Local>> {
    if ts_ms <= 0 {
        return None;
    }
    Local.timestamp_millis_opt(ts_ms).single()
}

pub fn format_hhmm(ts_ms: i64) -> String {
    local_datetime(ts_ms)
        .map(|dt| dt.format("%H:%M").to_string())
        .unwrap_or_default()
}

pub fn format_short_time(ts_ms: i64) -> String {
    let Some(dt) = local_datetime(ts_ms) else {
        return String::new();
    };
    let today = Local::now().date_naive();
    let date = dt.date_naive();
    if date == today {
        dt.format("%H:%M").to_string()
    } else if today.signed_duration_since(date).num_days() == 1 {
        "Вчера".to_owned()
    } else {
        format!("{} {}", date.day(), ru_month_short(date.month()))
    }
}

fn ru_month_short(month: u32) -> &'static str {
    match month {
        1 => "янв",
        2 => "фев",
        3 => "мар",
        4 => "апр",
        5 => "мая",
        6 => "июн",
        7 => "июл",
        8 => "авг",
        9 => "сен",
        10 => "окт",
        11 => "ноя",
        12 => "дек",
        _ => "",
    }
}

/// Truncate a string to fit within `max_width` terminal columns, adding `…` if cut.
pub fn truncate_to_width(s: &str, max_width: usize) -> String {
    if max_width == 0 {
        return String::new();
    }
    if UnicodeWidthStr::width(s) <= max_width {
        return s.to_owned();
    }
    if max_width == 1 {
        return "…".to_owned();
    }
    let mut out = String::new();
    let mut used = 0usize;
    let limit = max_width - 1;
    for ch in s.chars() {
        let cw = UnicodeWidthChar::width(ch).unwrap_or(0);
        if used + cw > limit {
            break;
        }
        out.push(ch);
        used += cw;
    }
    out.push('…');
    out
}

fn slice_from_width(s: &str, skip_cols: usize, max_width: usize) -> String {
    let mut skipped = 0usize;
    let mut out = String::new();
    let mut used = 0usize;
    for ch in s.chars() {
        let cw = UnicodeWidthChar::width(ch).unwrap_or(0);
        if skipped < skip_cols {
            skipped += cw;
            continue;
        }
        if used + cw > max_width {
            break;
        }
        out.push(ch);
        used += cw;
    }
    out
}

/// Unicode-aware word wrapping preserving explicit newlines.
fn wrap_text(text: &str, max_width: usize) -> Vec<String> {
    let max_width = max_width.max(4);
    let mut result = Vec::new();
    for raw_line in text.split('\n') {
        if raw_line.is_empty() {
            result.push(String::new());
            continue;
        }
        let mut current = String::new();
        let mut current_w = 0usize;

        for word in raw_line.split_inclusive(' ') {
            let word_w = UnicodeWidthStr::width(word);
            if current_w > 0 && current_w + word_w > max_width {
                result.push(current.trim_end().to_owned());
                current.clear();
                current_w = 0;
            }
            if word_w > max_width {
                for ch in word.chars() {
                    let cw = UnicodeWidthChar::width(ch).unwrap_or(0);
                    if current_w + cw > max_width && !current.is_empty() {
                        result.push(std::mem::take(&mut current));
                        current_w = 0;
                    }
                    current.push(ch);
                    current_w += cw;
                }
            } else {
                current.push_str(word);
                current_w += word_w;
            }
        }
        if !current.is_empty() {
            result.push(current.trim_end().to_owned());
        }
    }
    if result.is_empty() {
        result.push(String::new());
    }
    result
}
