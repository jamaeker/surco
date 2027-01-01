use super::{
    App, ContentMode, DeleteTarget, Focus, Modal, RecentTab, SearchTab, SidebarEntry,
    ToolbarAction, TopRange, TopTab, TrackColumn, TrackLink, ViewTabAction,
};
use crate::soloist::SoloistState;
use ratatui::{
    Frame,
    layout::{Alignment, Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{
        Block, BorderType, Borders, Cell, Clear, List, ListItem, Paragraph, Row, Table, Wrap,
    },
};
use ratatui_image::{Resize, StatefulImage};

const SPOTIFY_GREEN: Color = Color::Rgb(29, 185, 84);
const SURFACE_DARK: Color = Color::Rgb(22, 24, 28);
const SURFACE_HIGHLIGHT: Color = Color::Rgb(38, 44, 52);
const TEXT_PRIMARY: Color = Color::Rgb(242, 244, 248);
const TEXT_MUTED: Color = Color::Rgb(148, 156, 168);
const BORDER_IDLE: Color = Color::Rgb(58, 64, 74);
const DANGER_RED: Color = Color::Rgb(235, 87, 87);
const PROGRESS_AMBER: Color = Color::Rgb(255, 191, 0);
const ACCENT_GOLD: Color = Color::Rgb(242, 201, 76);

const SPINNER: &[&str] = &["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LayoutMode {
    Wide,   // >= 145 cols: 3 columns side-by-side
    Medium, // 95..145 cols: Left column (Sidebar over Inspector), Right column (Center full height)
    Narrow, // < 95 cols: Stacked vertically (Top: Sidebar+Inspector, Bottom: Center 100% width)
}

pub fn draw(f: &mut Frame, app: &mut App) {
    let area = f.area();

    f.render_widget(
        Block::default().style(Style::default().bg(SURFACE_DARK).fg(TEXT_PRIMARY)),
        area,
    );

    let mode = if area.width >= 145 {
        LayoutMode::Wide
    } else if area.width >= 95 {
        LayoutMode::Medium
    } else {
        LayoutMode::Narrow
    };

    let spacious = area.height >= 30;
    let np_height = if spacious && app.now_playing_track().is_some() {
        6
    } else {
        5
    };
    let toolbar_height = if spacious { 3 } else { 2 };
    let root = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Min(10),                // Main responsive body
            Constraint::Length(toolbar_height), // Action toolbar
            Constraint::Length(np_height),      // Sonando ahora + controles
        ])
        .split(area);

    app.areas = Default::default();
    app.areas.player = root[2];

    match mode {
        LayoutMode::Wide => {
            let sidebar_w = ((area.width as u32 * 22 / 100) as u16).clamp(30, 44);
            // Grow with the window, but no wider than a square cover can fill.
            let cover_w = root[0].height.saturating_sub(16) * 2 + 4;
            let inspector_w = (area.width / 5).clamp(28, cover_w.clamp(36, 64));
            let body = Layout::default()
                .direction(Direction::Horizontal)
                .constraints([
                    Constraint::Length(sidebar_w),
                    Constraint::Min(44),
                    Constraint::Length(inspector_w),
                ])
                .split(root[0]);

            // The library takes what it needs (up to half) and the queue fills the rest.
            let library_h = (app.sidebar_entries.len() as u16 + 2).min(body[0].height / 2);
            let mut sidebar = body[0];
            if sidebar.height - library_h >= 8 {
                sidebar.height = library_h;
                app.areas.queue = Rect {
                    y: sidebar.bottom(),
                    height: body[0].height - library_h,
                    ..sidebar
                };
                draw_docked_queue(f, app, app.areas.queue);
            }
            app.areas.sidebar = sidebar;
            draw_sidebar(f, app, sidebar);
            draw_center(f, app, body[1]);
            draw_inspector(f, app, body[2], false);
        }
        LayoutMode::Medium => {
            let left_w = ((area.width as u32 * 28 / 100) as u16).clamp(28, 36);
            let cols = Layout::default()
                .direction(Direction::Horizontal)
                .constraints([Constraint::Length(left_w), Constraint::Min(40)])
                .split(root[0]);

            // Stack Biblioteca on top + Cover/Inspector below in the left rail
            let inspector_h = if cols[0].height >= 30 {
                (cols[0].height / 2).clamp(15, 22)
            } else {
                (cols[0].height / 2).clamp(10, 15)
            };
            let left_stack = Layout::default()
                .direction(Direction::Vertical)
                .constraints([Constraint::Min(8), Constraint::Length(inspector_h)])
                .split(cols[0]);

            app.areas.sidebar = left_stack[0];
            draw_sidebar(f, app, left_stack[0]);
            draw_inspector(f, app, left_stack[1], false);
            draw_center(f, app, cols[1]);
        }
        LayoutMode::Narrow => {
            if root[0].height >= 22 {
                // Top compact strip: Sidebar (left) + horizontal Cover/Inspector (right)
                // Bottom: Filter + Tracks at 100% width!
                let top_h = (root[0].height / 3).clamp(8, 12);
                let vstack = Layout::default()
                    .direction(Direction::Vertical)
                    .constraints([Constraint::Length(top_h), Constraint::Min(10)])
                    .split(root[0]);

                let top_row = Layout::default()
                    .direction(Direction::Horizontal)
                    .constraints([Constraint::Percentage(48), Constraint::Percentage(52)])
                    .split(vstack[0]);

                app.areas.sidebar = top_row[0];
                draw_sidebar(f, app, top_row[0]);
                draw_inspector(f, app, top_row[1], true);
                draw_center(f, app, vstack[1]);
            } else {
                // Ultra-compact terminal: show focused panel at 100% width
                if app.focus == Focus::Sidebar {
                    app.areas.sidebar = root[0];
                    draw_sidebar(f, app, root[0]);
                } else {
                    draw_center(f, app, root[0]);
                }
            }
        }
    }

    draw_toolbar(f, app, root[1]);
    draw_now_playing_bar(f, app, root[2]);

    if let Some(Modal::Artists(artists, selected)) = &app.modal {
        let popup = centered_rect(60, artists.len().min(12) as u16 + 2, area);
        f.render_widget(Clear, popup);
        let block = Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(SPOTIFY_GREEN))
            .style(Style::default().bg(SURFACE_DARK))
            .title(" Elegir artista ")
            .title_bottom(" ↑/↓ · Enter · Esc ");
        let inner = block.inner(popup);
        f.render_widget(block, popup);
        let start = (selected + 1).saturating_sub(inner.height as usize);
        for (i, artist) in artists
            .iter()
            .enumerate()
            .skip(start)
            .take(inner.height as usize)
        {
            let rect = Rect::new(inner.x, inner.y + (i - start) as u16, inner.width, 1);
            app.areas.artist_choices.push((rect, i));
            let style = if i == *selected {
                Style::default().fg(PROGRESS_AMBER).bg(SURFACE_HIGHLIGHT)
            } else {
                Style::default().fg(TEXT_PRIMARY)
            };
            f.render_widget(
                Paragraph::new(format!(" {}", sanitize_cell(&artist.name))).style(style),
                rect,
            );
        }
    } else if matches!(app.modal, Some(Modal::Queue | Modal::Lyrics)) {
        draw_playback_panel(f, app, root[0]);
    } else if let Some(modal) = &app.modal {
        draw_modal(f, app, modal, area);
    }
}

fn progress_color(ratio: f64) -> Color {
    let (start, end, t) = if ratio <= 0.5 {
        (SPOTIFY_GREEN, PROGRESS_AMBER, ratio * 2.0)
    } else {
        (PROGRESS_AMBER, DANGER_RED, (ratio - 0.5) * 2.0)
    };
    blend_rgb(start, end, t)
}

fn blend_rgb(start: Color, end: Color, t: f64) -> Color {
    let blend = |a: u8, b: u8| (a as f64 + (b as f64 - a as f64) * t).round() as u8;
    match (start, end) {
        (Color::Rgb(r, g, b), Color::Rgb(rr, gg, bb)) => {
            Color::Rgb(blend(r, rr), blend(g, gg), blend(b, bb))
        }
        _ => start,
    }
}

fn draw_now_playing_bar(f: &mut Frame, app: &mut App, area: Rect) {
    let spinner = if app.loading_count > 0 {
        format!("{} ", SPINNER[app.spinner_tick % SPINNER.len()])
    } else {
        "● ".to_string()
    };

    let user_name = app
        .user
        .as_ref()
        .map(|u| u.name().to_string())
        .unwrap_or_else(|| "Conectando…".to_string());

    let device_badge = app
        .now_playing
        .as_ref()
        .and_then(|cp| cp.device.as_ref())
        .map(|d| format!("Vol {}% · {}", app.current_volume, d.name))
        .unwrap_or_else(|| match &app.soloist_state {
            SoloistState::ManagedRunning | SoloistState::ExternalRunning => {
                format!("Vol {}% · Soloist", app.current_volume)
            }
            SoloistState::NeedsSetup(_) => "Soloist sin configurar".to_string(),
            SoloistState::NotInstalled => "Sin Soloist".to_string(),
        });

    let header_title = if area.width >= 95 {
        format!(" {spinner}Surco · {user_name} · {device_badge} ")
    } else {
        format!(" {spinner}Surco · {device_badge} ")
    };

    let outer = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(if app.now_playing_track().is_some() {
            SPOTIFY_GREEN
        } else {
            BORDER_IDLE
        }))
        .title(Span::styled(
            header_title,
            Style::default()
                .fg(SPOTIFY_GREEN)
                .add_modifier(Modifier::BOLD),
        ));
    let inner = outer.inner(area);
    f.render_widget(outer, area);

    let (icon, title, artist, album, prog_ms, dur_ms) = if let Some(cp) = &app.now_playing {
        if let Some(t) = &cp.item {
            (
                if cp.is_playing { "\u{f040a}" } else { "\u{f03e4}" },
                sanitize_cell(&t.name),
                sanitize_cell(&t.artists_str()),
                sanitize_cell(t.album_name()),
                app.now_playing_progress_ms(),
                t.duration_ms,
            )
        } else {
            (
                "\u{f04db}",
                "Sin reproducción activa".to_string(),
                String::new(),
                String::new(),
                0,
                0,
            )
        }
    } else {
        (
            "\u{f04db}",
            "Sin reproducción activa".to_string(),
            String::new(),
            String::new(),
            0,
            0,
        )
    };

    // Player icons are Material Design glyphs from Nerd Fonts; the trailing letter is the shortcut.
    let np_liked = app.is_now_playing_liked();
    let (fav_icon, fav_fg, fav_bg) = if np_liked {
        ("\u{f02d1}", Color::Black, SPOTIFY_GREEN)
    } else {
        ("\u{f02d5}", TEXT_MUTED, SURFACE_HIGHLIGHT)
    };
    let (shuf_fg, shuf_bg) = if app.shuffle_enabled {
        (Color::Black, SPOTIFY_GREEN)
    } else {
        (TEXT_MUTED, SURFACE_HIGHLIGHT)
    };
    let (rep_icon, rep_fg, rep_bg) = match app.repeat_mode.as_str() {
        "context" => ("\u{f0456}", Color::Black, SPOTIFY_GREEN),
        "track" => ("\u{f0458}", Color::Black, ACCENT_GOLD),
        _ => ("\u{f0456}", TEXT_MUTED, SURFACE_HIGHLIGHT),
    };
    let is_playing_now = app
        .now_playing
        .as_ref()
        .map(|cp| cp.is_playing)
        .unwrap_or(false);
    let toggle_icon = if is_playing_now { "\u{f03e4}" } else { "\u{f040a}" };

    use ToolbarAction::*;
    let quick_buttons: [ButtonDef; BUTTON_COLUMNS] = [
        ("\u{f049d}", "", "z", ShuffleToggle, shuf_fg, shuf_bg),
        (rep_icon, "", "R", RepeatCycle, rep_fg, rep_bg),
        ("\u{f04ae}", "", "", PlaybackPrev, TEXT_MUTED, SURFACE_HIGHLIGHT),
        (toggle_icon, "", "", PlaybackToggle, TEXT_PRIMARY, SURFACE_HIGHLIGHT),
        ("\u{f04ad}", "", "", PlaybackNext, TEXT_MUTED, SURFACE_HIGHLIGHT),
        ("\u{f075e}", "", "", VolumeDown, TEXT_MUTED, SURFACE_HIGHLIGHT),
        ("\u{f075d}", "", "", VolumeUp, TEXT_MUTED, SURFACE_HIGHLIGHT),
        ("\u{f04c3}", "Disp", "D", Devices, TEXT_PRIMARY, SURFACE_HIGHLIGHT),
        (fav_icon, "Fav", "f", NowPlayingFavorite, fav_fg, fav_bg),
        ("\u{f0412}", "Lista", "A", NowPlayingAddToPlaylist, ACCENT_GOLD, SURFACE_HIGHLIGHT),
    ];

    let track_line = if artist.is_empty() {
        Line::from(vec![
            Span::styled(format!(" {icon} "), Style::default().fg(TEXT_MUTED)),
            Span::styled(title, Style::default().fg(TEXT_MUTED)),
        ])
    } else {
        Line::from(vec![
            Span::styled(
                format!(" {icon} "),
                Style::default()
                    .fg(SPOTIFY_GREEN)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                title,
                Style::default()
                    .fg(TEXT_PRIMARY)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(" — ", Style::default().fg(TEXT_MUTED)),
            Span::styled(
                artist,
                Style::default()
                    .fg(SPOTIFY_GREEN)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(format!(" · {album}"), Style::default().fg(TEXT_MUTED)),
        ])
    };

    let render_progress = |f: &mut Frame, app: &mut App, rect: Rect| {
        if dur_ms > 0 {
            let ratio = (app.bar_position_ms(prog_ms) / dur_ms as f64).clamp(0.0, 1.0);
            let time_str = format!(
                " {} / {} ",
                crate::models::format_duration(prog_ms),
                crate::models::format_duration(dur_ms)
            );
            let bar_w = rect
                .width
                .saturating_sub(time_str.chars().count() as u16 + 3) as usize;
            app.areas.progress = Rect::new(rect.x + 1, rect.y, bar_w as u16, rect.height);
            // Fade in the leading half-block as playback crosses each terminal cell.
            let position = bar_w as f64 * ratio;
            let filled = position.floor() as usize;
            let color = progress_color(ratio);
            let mut bar_line = Line::from(vec![
                Span::raw(" "),
                Span::styled("▄".repeat(filled), Style::default().fg(color)),
            ]);
            if filled < bar_w {
                let edge = blend_rgb(BORDER_IDLE, color, position.fract());
                bar_line.push_span(Span::styled("▄", Style::default().fg(edge)));
                bar_line.push_span(Span::styled(
                    "▄".repeat(bar_w - filled - 1),
                    Style::default().fg(BORDER_IDLE),
                ));
            }
            bar_line.push_span(Span::styled(time_str, Style::default().fg(TEXT_MUTED)));
            f.render_widget(Paragraph::new(bar_line), rect);
        }
    };

    let rows = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(1),
        Constraint::Length(1),
    ])
    .split(inner);
    let tick = app.spinner_tick.wrapping_sub(app.player_tick);
    let offset = scroll_offset(track_line.width(), rows[0].width, tick);
    let mut x = 0;
    for (i, span) in track_line.spans.iter().enumerate() {
        let end = x + span.width();
        if i == 3 || i == 4 {
            let start = (x + if i == 4 { 3 } else { 0 }).saturating_sub(offset);
            let stop = end.saturating_sub(offset).min(rows[0].width as usize);
            if start < stop {
                let rect = Rect::new(
                    rows[0].x + start as u16,
                    rows[0].y,
                    (stop - start) as u16,
                    1,
                );
                app.areas.links.push((
                    rect,
                    if i == 3 {
                        TrackLink::Artist
                    } else {
                        TrackLink::Album
                    },
                    true,
                ));
            }
        }
        x = end;
    }
    draw_scrolling_line(f, track_line, rows[0], tick);
    render_progress(
        f,
        app,
        Rect {
            height: rows[1].height.min(1),
            ..rows[1]
        },
    );
    render_button_row(f, app, rows[2], &quick_buttons);
}

fn scroll_offset(width: usize, available: u16, tick: usize) -> usize {
    let overflow = width.saturating_sub(available as usize);
    // Pause at both ends before reversing direction.
    let half = overflow + 6;
    let phase = (tick / 2) % (half * 2);
    phase.min(half * 2 - phase).saturating_sub(3).min(overflow)
}

fn draw_scrolling_line(f: &mut Frame, line: Line, area: Rect, tick: usize) {
    let offset = scroll_offset(line.width(), area.width, tick);
    f.render_widget(Paragraph::new(line).scroll((0, offset as u16)), area);
}

/// Both button rows share this column count so their buttons line up.
const BUTTON_COLUMNS: usize = 10;

/// Icon, label, shortcut, action, foreground, background.
type ButtonDef<'a> = (&'a str, &'a str, &'a str, ToolbarAction, Color, Color);

fn render_button_row(
    f: &mut Frame,
    app: &mut App,
    area: Rect,
    buttons: &[ButtonDef; BUTTON_COLUMNS],
) {
    if area.is_empty() {
        return;
    }
    // Span the whole area with columns that never depend on the labels.
    let n = BUTTON_COLUMNS as u16;
    let gap = if area.width >= 60 { 2 } else { 1 };
    let left = area.x + 1;
    let span = area.width.saturating_sub(2) + gap;
    for (i, &(icon, label, key, action, fg, bg)) in (0..n).zip(buttons) {
        let x = left + span * i / n;
        let w = (left + span * (i + 1) / n).saturating_sub(gap + x);
        if w == 0 {
            continue;
        }
        let rect = Rect::new(x, area.y, w, 1);
        app.areas.buttons.push((rect, action));
        let style = Style::default().fg(fg).bg(bg).add_modifier(Modifier::BOLD);
        let mut text = icon.to_string();
        let key_width = if key.is_empty() { 0 } else { 2 };
        if !label.is_empty() && Span::raw(label).width() + 2 + key_width <= w as usize {
            text = format!("{icon} {label}");
        }
        let mut line = Line::from(Span::styled(text, style));
        if !key.is_empty() {
            line.push_span(Span::styled(
                format!(" {key}"),
                style.fg(blend_rgb(fg, bg, 0.4)),
            ));
        }
        f.render_widget(Paragraph::new(line).centered().style(style), rect);
    }
}

fn draw_sidebar(f: &mut Frame, app: &mut App, area: Rect) {
    let focused = app.focus == Focus::Sidebar;
    let border_color = if focused { SPOTIFY_GREEN } else { BORDER_IDLE };

    let items: Vec<ListItem> = app
        .sidebar_entries
        .iter()
        .map(|entry| {
            let is_active = *entry == app.active_sidebar;
            let (icon, label, meta) = match entry {
                SidebarEntry::NowPlaying => {
                    let meta = app
                        .now_playing
                        .as_ref()
                        .map(|cp| if cp.is_playing { " \u{f040a}" } else { " \u{f03e4}" })
                        .unwrap_or("");
                    ("\u{f0386} ", "Sonando ahora".to_string(), meta.to_string())
                }
                SidebarEntry::Recent => ("\u{f02da} ", "Recientes".to_string(), "".to_string()),
                SidebarEntry::TopMusic => ("\u{f0538} ", "Top música".to_string(), "".to_string()),
                SidebarEntry::ReleaseRadar => {
                    ("\u{f0437} ", "Radar novedades".to_string(), "".to_string())
                }
                SidebarEntry::LikedSongs => {
                    ("\u{f02d1} ", "Canciones que te gustan".to_string(), "".to_string())
                }
                SidebarEntry::SavedAlbums => {
                    ("\u{f0025} ", "Álbumes guardados".to_string(), "".to_string())
                }
                SidebarEntry::Search => ("\u{f0349} ", "Buscar en Spotify".to_string(), "".to_string()),
                SidebarEntry::Playlist(pi) => {
                    if let Some(pl) = app.playlists.get(*pi) {
                        let lock = if pl.public == Some(false) {
                            "\u{f033e} "
                        } else {
                            "\u{f0cb8} "
                        };
                        (lock, pl.name.clone(), format!(" ({})", pl.total_tracks()))
                    } else {
                        ("\u{f0cb8} ", "Playlist".to_string(), "".to_string())
                    }
                }
            };

            let style = if is_active {
                Style::default()
                    .fg(SPOTIFY_GREEN)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(TEXT_PRIMARY)
            };

            ListItem::new(Line::from(vec![
                Span::styled(
                    icon,
                    Style::default().fg(if is_active { SPOTIFY_GREEN } else { TEXT_MUTED }),
                ),
                Span::styled(label, style),
                Span::styled(meta, Style::default().fg(TEXT_MUTED)),
            ]))
        })
        .collect();

    let title = format!(" Biblioteca ({}) ", app.playlists.len());
    let list = List::new(items)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(Style::default().fg(border_color))
                .title(Span::styled(
                    title,
                    Style::default()
                        .fg(if focused { SPOTIFY_GREEN } else { TEXT_PRIMARY })
                        .add_modifier(Modifier::BOLD),
                )),
        )
        .highlight_style(
            Style::default()
                .bg(SURFACE_HIGHLIGHT)
                .fg(TEXT_PRIMARY)
                .add_modifier(Modifier::BOLD),
        )
        .highlight_symbol("▸ ");

    f.render_stateful_widget(list, area, &mut app.sidebar_state);
}

fn draw_center(f: &mut Frame, app: &mut App, area: Rect) {
    let has_tabs = matches!(
        app.content_mode,
        ContentMode::SearchResults | ContentMode::Recent | ContentMode::TopMusic
    );
    app.areas.view_tabs.clear();

    let (filter_area, tabs_area, table_area) = if has_tabs {
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(3),
                Constraint::Length(3),
                Constraint::Min(5),
            ])
            .split(area);
        (chunks[0], Some(chunks[1]), chunks[2])
    } else {
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Length(3), Constraint::Min(5)])
            .split(area);
        (chunks[0], None, chunks[1])
    };

    app.areas.filter = filter_area;
    app.areas.content = table_area;
    // After growing the window or filtering, scroll back instead of leaving blank rows.
    let visible_rows = table_area.height.saturating_sub(3) as usize;
    let max_offset = app.visible_content_len().saturating_sub(visible_rows);
    let offset = app.table_state.offset_mut();
    *offset = (*offset).min(max_offset);

    let filter_focused = app.focus == Focus::Filter;
    let filter_border = if filter_focused {
        SPOTIFY_GREEN
    } else if !app.filter_query.is_empty() {
        ACCENT_GOLD
    } else {
        BORDER_IDLE
    };

    let filter_text = if app.filter_query.is_empty() && !filter_focused {
        Span::styled(
            if area.width >= 60 {
                "Pulsa / para filtrar por canción, artista, álbum o año…"
            } else {
                "Pulsa / para filtrar…"
            },
            Style::default().fg(TEXT_MUTED),
        )
    } else {
        let cursor = if filter_focused { "▌" } else { "" };
        Span::styled(
            format!("{}{}", app.filter_query, cursor),
            Style::default().fg(TEXT_PRIMARY),
        )
    };

    let filter_box = Paragraph::new(Line::from(vec![
        Span::styled(" \u{f0349} ", Style::default().fg(SPOTIFY_GREEN)),
        filter_text,
    ]))
    .block(
        Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(filter_border))
            .title(Span::styled(" Filtro ", Style::default().fg(TEXT_MUTED))),
    );
    f.render_widget(filter_box, filter_area);

    if let Some(t_area) = tabs_area {
        draw_view_tabs(f, app, t_area);
    }

    let content_focused = app.focus == Focus::Content;
    let border_color = if content_focused {
        SPOTIFY_GREEN
    } else {
        BORDER_IDLE
    };

    let title = match &app.content_mode {
        ContentMode::Albums => format!(
            " Álbumes guardados ({}) ",
            app.filtered_album_indices().len()
        ),
        ContentMode::Recent => match app.recent_tab {
            RecentTab::Tracks => format!(
                " \u{f02da} Recientes · Canciones ({}) ",
                app.filtered_track_indices().len()
            ),
            RecentTab::Albums => format!(
                " \u{f02da} Recientes · Álbumes ({}) ",
                app.filtered_album_indices().len()
            ),
        },
        ContentMode::TopMusic => match app.top_tab {
            TopTab::Tracks => format!(
                " \u{f0538} Top Canciones · {} ({}) ",
                app.top_range.label(),
                app.filtered_track_indices().len()
            ),
            TopTab::Artists => format!(
                " \u{f0538} Top Grupos · {} ({}) ",
                app.top_range.label(),
                app.filtered_artist_indices().len()
            ),
        },
        ContentMode::ReleaseRadar => format!(
            " \u{f0437} Radar de novedades ({}) [Enter abrir disco · r actualizar] ",
            app.filtered_album_indices().len()
        ),
        ContentMode::AlbumTracks { album, .. } => format!(
            " Álbum: {} ({}) — {} ({}) [Esc] ",
            album.name,
            album.release_year(),
            album.artists_str(),
            app.filtered_track_indices().len()
        ),
        ContentMode::ArtistAlbums { artist, .. } => format!(
            " \u{f0803} {} ({}) [Enter abrir · Esc] ",
            artist.name,
            app.filtered_album_indices().len()
        ),
        ContentMode::SearchResults => {
            if let Some(sr) = &app.search_results {
                let kind = match sr.tab {
                    SearchTab::Tracks => {
                        format!("Canciones ({})", app.filtered_track_indices().len())
                    }
                    SearchTab::Albums => format!("Álbumes ({})", app.filtered_album_indices().len()),
                    SearchTab::Artists => {
                        format!("Grupos ({})", app.filtered_artist_indices().len())
                    }
                };
                format!(" «{}» · {} [s nueva] ", sr.query, kind)
            } else {
                " Búsqueda en Spotify ".to_string()
            }
        }
        ContentMode::Tracks => match app.active_sidebar {
            SidebarEntry::NowPlaying => {
                " \u{f0386} Sonando ahora ([f] Favoritos · [A] A lista) ".to_string()
            }
            SidebarEntry::LikedSongs => format!(
                " \u{f02d1} Canciones que te gustan ({}) ",
                app.filtered_track_indices().len()
            ),
            SidebarEntry::Playlist(pi) => {
                let name = app
                    .playlists
                    .get(pi)
                    .map(|p| p.name.as_str())
                    .unwrap_or("Playlist");
                format!(" \u{f0cb8} {name} ({}) ", app.filtered_track_indices().len())
            }
            _ => " Canciones ".to_string(),
        },
    };

    let table_block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(border_color))
        .title(Span::styled(
            title,
            Style::default()
                .fg(if content_focused {
                    SPOTIFY_GREEN
                } else {
                    TEXT_PRIMARY
                })
                .add_modifier(Modifier::BOLD),
        ));

    if app.is_showing_artists() {
        let indices = app.filtered_artist_indices();
        let artists = app.active_artists_slice();
        let header = Row::new(vec!["#", "Grupo / Artista", "Acción"]).style(
            Style::default()
                .fg(TEXT_MUTED)
                .add_modifier(Modifier::BOLD),
        );

        let rows: Vec<Row> = indices
            .iter()
            .enumerate()
            .filter_map(|(pos, &idx)| {
                let ar = artists.get(idx)?;
                Some(Row::new(vec![
                    Cell::from(format!("{:>3}", pos + 1)).style(Style::default().fg(TEXT_MUTED)),
                    Cell::from(sanitize_cell(&ar.name)).style(Style::default().fg(TEXT_PRIMARY)),
                    Cell::from("Enter → álbumes").style(Style::default().fg(TEXT_MUTED)),
                ]))
            })
            .collect();

        let table = Table::new(
            rows,
            [
                Constraint::Length(4),
                Constraint::Min(20),
                Constraint::Length(17),
            ],
        )
        .header(header)
        .block(table_block)
        .row_highlight_style(
            Style::default()
                .bg(SURFACE_HIGHLIGHT)
                .fg(SPOTIFY_GREEN)
                .add_modifier(Modifier::BOLD),
        );
        f.render_stateful_widget(table, table_area, &mut app.table_state);
    } else if app.is_showing_albums() {
        let indices = app.filtered_album_indices();
        let albums = app.active_albums_slice();
        let is_radar = matches!(app.content_mode, ContentMode::ReleaseRadar);
        let show_tracks_col = table_area.width >= 72;
        let date_col_label = if is_radar { "Fecha" } else { "Año" };
        let date_col_w = if is_radar { 11 } else { 6 };

        let header = if show_tracks_col {
            Row::new(vec!["#", "Álbum", "Artista", "Pistas", date_col_label])
        } else {
            Row::new(vec!["#", "Álbum", "Artista", date_col_label])
        }
        .style(
            Style::default()
                .fg(TEXT_MUTED)
                .add_modifier(Modifier::BOLD),
        );

        let rows: Vec<Row> = indices
            .iter()
            .enumerate()
            .filter_map(|(pos, &idx)| {
                let a = albums.get(idx)?;
                let mut cells = vec![
                    Cell::from(format!("{:>3}", pos + 1)).style(Style::default().fg(TEXT_MUTED)),
                    Cell::from(sanitize_cell(&a.name)).style(Style::default().fg(TEXT_PRIMARY)),
                    Cell::from(sanitize_cell(&a.artists_str())).style(Style::default().fg(TEXT_MUTED)),
                ];
                if show_tracks_col {
                    let tracks_str = a
                        .total_tracks
                        .map(|n| format!("{n:>3}"))
                        .unwrap_or_else(|| "  —".to_string());
                    cells.push(Cell::from(tracks_str).style(Style::default().fg(TEXT_MUTED)));
                }
                let date_str = if is_radar {
                    a.release_date
                        .clone()
                        .unwrap_or_else(|| a.release_year())
                } else {
                    a.release_year()
                };
                cells.push(Cell::from(date_str).style(Style::default().fg(ACCENT_GOLD)));
                Some(Row::new(cells))
            })
            .collect();

        let widths: Vec<Constraint> = if show_tracks_col {
            vec![
                Constraint::Length(4),
                Constraint::Percentage(44),
                Constraint::Percentage(34),
                Constraint::Length(7),
                Constraint::Length(date_col_w),
            ]
        } else {
            vec![
                Constraint::Length(4),
                Constraint::Percentage(52),
                Constraint::Percentage(34),
                Constraint::Length(date_col_w),
            ]
        };

        let table = Table::new(rows, widths)
            .header(header)
            .block(table_block)
            .row_highlight_style(
                Style::default()
                    .bg(SURFACE_HIGHLIGHT)
                    .fg(SPOTIFY_GREEN)
                    .add_modifier(Modifier::BOLD),
            );
        f.render_stateful_widget(table, table_area, &mut app.table_state);
    } else {
        // Responsive columns for Tracks table so titles/artists stay readable at any width!
        let indices = app.filtered_track_indices();
        use TrackColumn::*;
        let show_album = table_area.width >= 82;
        let show_year = table_area.width >= 64;
        let mut columns = vec![
            (Original, "#", Constraint::Length(4)),
            (Favorite, "\u{f02d1}", Constraint::Length(2)),
            (Title, "Canción", Constraint::Fill(4)),
            (Artist, "Artista", Constraint::Fill(3)),
        ];
        if show_album {
            columns.push((Album, "Álbum", Constraint::Fill(3)));
        }
        if show_year {
            columns.push((Year, "Año", Constraint::Length(5)));
        }
        columns.push((Duration, "Dur.", Constraint::Length(6)));
        let widths: Vec<_> = columns.iter().map(|c| c.2).collect();
        let inner = table_block.inner(table_area);
        let cells = Layout::horizontal(widths.clone())
            .spacing(1)
            .flex(ratatui::layout::Flex::Start)
            .split(Rect {
                height: inner.height.min(1),
                ..inner
            });
        let mut labels = Vec::new();
        for ((column, label, _), rect) in columns.iter().zip(cells.iter()) {
            app.areas.headers.push((*rect, *column));
            let suffix = match app.sort {
                Some((active, desc)) if active == *column => {
                    if desc {
                        "↓"
                    } else {
                        "↑"
                    }
                }
                _ => "",
            };
            labels.push(format!("{label}{suffix}"));
        }
        let header =
            Row::new(labels).style(Style::default().fg(TEXT_MUTED).add_modifier(Modifier::BOLD));
        let tracks = app.active_tracks_slice();
        let np_uri = app.now_playing_track().map(|t| t.uri.as_str());
        let np_playing = app
            .now_playing
            .as_ref()
            .map(|cp| cp.is_playing)
            .unwrap_or(false);

        let rows: Vec<Row> = indices
            .iter()
            .enumerate()
            .filter_map(|(pos, &idx)| {
                let t = tracks.get(idx)?;
                let is_current = np_uri == Some(t.uri.as_str()) && !t.uri.is_empty();
                let num_cell = if is_current {
                    let sym = if np_playing { "  \u{f040a}" } else { "  \u{f03e4}" };
                    Cell::from(sym).style(
                        Style::default()
                            .fg(SPOTIFY_GREEN)
                            .add_modifier(Modifier::BOLD),
                    )
                } else {
                    Cell::from(format!("{:>3}", pos + 1)).style(Style::default().fg(TEXT_MUTED))
                };
                let fav_cell = if app.is_liked(&t.uri) {
                    Cell::from("\u{f02d1}").style(
                        Style::default()
                            .fg(SPOTIFY_GREEN)
                            .add_modifier(Modifier::BOLD),
                    )
                } else {
                    Cell::from("\u{f02d5}").style(Style::default().fg(BORDER_IDLE))
                };
                let title_style = if is_current {
                    Style::default()
                        .fg(SPOTIFY_GREEN)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default().fg(TEXT_PRIMARY)
                };
                let mut cells = vec![
                    num_cell,
                    fav_cell,
                    Cell::from(sanitize_cell(&t.name)).style(title_style),
                    Cell::from(sanitize_cell(&t.artists_str())).style(Style::default().fg(TEXT_MUTED)),
                ];
                if show_album {
                    cells.push(
                        Cell::from(sanitize_cell(t.album_name())).style(Style::default().fg(TEXT_MUTED)),
                    );
                }
                if show_year {
                    cells.push(Cell::from(t.release_year()).style(Style::default().fg(ACCENT_GOLD)));
                }
                cells.push(Cell::from(t.duration_str()).style(Style::default().fg(TEXT_MUTED)));
                Some(Row::new(cells))
            })
            .collect();

        let table = Table::new(rows, widths)
            .header(header)
            .block(table_block)
            .row_highlight_style(
                Style::default()
                    .bg(SURFACE_HIGHLIGHT)
                    .fg(SPOTIFY_GREEN)
                    .add_modifier(Modifier::BOLD),
            );
        f.render_stateful_widget(table, table_area, &mut app.table_state);

        let Some(pos) = app.table_state.selected() else {
            return;
        };
        let Some(&idx) = indices.get(pos) else { return };
        let uri = &app.active_tracks_slice()[idx].uri;
        if app.selection_uri.as_ref() != Some(uri) {
            app.selection_uri = Some(uri.clone());
            app.selection_tick = app.spinner_tick;
        }
        let track = &app.active_tracks_slice()[idx];
        let tick = app.spinner_tick.wrapping_sub(app.selection_tick);
        let y = inner.y + 1 + pos.saturating_sub(app.table_state.offset()) as u16;
        if y >= inner.bottom() {
            return;
        }
        for ((column, _, _), cell) in columns.iter().zip(cells.iter()) {
            let text = match column {
                Title => sanitize_cell(&track.name),
                Artist => sanitize_cell(&track.artists_str()),
                Album => sanitize_cell(track.album_name()),
                _ => continue,
            };
            let line = Line::from(text);
            if cell.width > 0 && line.width() > cell.width as usize {
                let rect = Rect { y, ..*cell };
                let style = f.buffer_mut()[(rect.x, y)].style();
                f.render_widget(Clear, rect);
                f.render_widget(Block::default().style(style), rect);
                draw_scrolling_line(f, line.style(style), rect, tick);
            }
        }
    }
}

fn draw_view_tabs(f: &mut Frame, app: &mut App, area: Rect) {
    let (title, pills): (&str, Vec<(String, ViewTabAction, bool, Color)>) = match app.content_mode {
        ContentMode::SearchResults => {
            let (active_tab, nt, na, ng) = match &app.search_results {
                Some(sr) => (sr.tab, sr.tracks.len(), sr.albums.len(), sr.artists.len()),
                None => (SearchTab::Tracks, 0, 0, 0),
            };
            let compact = area.width < 60;
            let list = if compact {
                vec![
                    (
                        format!(" [1] Canc.({nt}) "),
                        ViewTabAction::Search(SearchTab::Tracks),
                        active_tab == SearchTab::Tracks,
                        SPOTIFY_GREEN,
                    ),
                    (
                        format!(" [2] Álb.({na}) "),
                        ViewTabAction::Search(SearchTab::Albums),
                        active_tab == SearchTab::Albums,
                        SPOTIFY_GREEN,
                    ),
                    (
                        format!(" [3] Grup.({ng}) "),
                        ViewTabAction::Search(SearchTab::Artists),
                        active_tab == SearchTab::Artists,
                        SPOTIFY_GREEN,
                    ),
                ]
            } else {
                vec![
                    (
                        format!(" [1] \u{f0387} Canciones ({nt}) "),
                        ViewTabAction::Search(SearchTab::Tracks),
                        active_tab == SearchTab::Tracks,
                        SPOTIFY_GREEN,
                    ),
                    (
                        format!(" [2] \u{f0025} Álbumes ({na}) "),
                        ViewTabAction::Search(SearchTab::Albums),
                        active_tab == SearchTab::Albums,
                        SPOTIFY_GREEN,
                    ),
                    (
                        format!(" [3] \u{f0803} Grupos ({ng}) "),
                        ViewTabAction::Search(SearchTab::Artists),
                        active_tab == SearchTab::Artists,
                        SPOTIFY_GREEN,
                    ),
                ]
            };
            (" Categorías (clic o 1 · 2 · 3) ", list)
        }
        ContentMode::Recent => {
            let nt = app.recent_tracks.len();
            let na = app.recent_albums.len();
            (
                " Recientes (clic o 1 · 2) ",
                vec![
                    (
                        format!(" [1] \u{f0387} Canciones ({nt}) "),
                        ViewTabAction::Recent(RecentTab::Tracks),
                        app.recent_tab == RecentTab::Tracks,
                        SPOTIFY_GREEN,
                    ),
                    (
                        format!(" [2] \u{f0025} Álbumes ({na}) "),
                        ViewTabAction::Recent(RecentTab::Albums),
                        app.recent_tab == RecentTab::Albums,
                        SPOTIFY_GREEN,
                    ),
                ],
            )
        }
        ContentMode::TopMusic => {
            let nt = app.top_tracks.len();
            let na = app.top_artists.len();
            let compact = area.width < 88;
            (
                " Top música (1·2 tipo · 3·4·5 periodo) ",
                vec![
                    (
                        if compact {
                            format!(" [1] Canc.({nt}) ")
                        } else {
                            format!(" [1] \u{f0387} Canciones ({nt}) ")
                        },
                        ViewTabAction::Top(TopTab::Tracks),
                        app.top_tab == TopTab::Tracks,
                        SPOTIFY_GREEN,
                    ),
                    (
                        if compact {
                            format!(" [2] Grup.({na}) ")
                        } else {
                            format!(" [2] \u{f0803} Grupos ({na}) ")
                        },
                        ViewTabAction::Top(TopTab::Artists),
                        app.top_tab == TopTab::Artists,
                        SPOTIFY_GREEN,
                    ),
                    (
                        if compact { " [3] 4s ".into() } else { " [3] 4 semanas ".into() },
                        ViewTabAction::TopPeriod(TopRange::Short),
                        app.top_range == TopRange::Short,
                        ACCENT_GOLD,
                    ),
                    (
                        if compact { " [4] 6m ".into() } else { " [4] 6 meses ".into() },
                        ViewTabAction::TopPeriod(TopRange::Medium),
                        app.top_range == TopRange::Medium,
                        ACCENT_GOLD,
                    ),
                    (
                        if compact { " [5] Todo ".into() } else { " [5] Siempre ".into() },
                        ViewTabAction::TopPeriod(TopRange::Long),
                        app.top_range == TopRange::Long,
                        ACCENT_GOLD,
                    ),
                ],
            )
        }
        _ => return,
    };

    let outer = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(BORDER_IDLE))
        .title(Span::styled(title, Style::default().fg(TEXT_MUTED)));
    let inner = outer.inner(area);
    f.render_widget(outer, area);

    let mut x = inner.x + 1;
    let gap = if inner.width >= 76 { 2 } else { 1 };
    for (label, action, active, active_bg) in pills {
        let w = Span::raw(label.as_str()).width() as u16;
        if x + w > inner.x + inner.width {
            break;
        }
        let rect = Rect {
            x,
            y: inner.y,
            width: w,
            height: 1,
        };
        app.areas.view_tabs.push((rect, action));
        let style = if active {
            Style::default()
                .fg(Color::Black)
                .bg(active_bg)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default()
                .fg(TEXT_PRIMARY)
                .bg(SURFACE_HIGHLIGHT)
        };
        f.render_widget(Paragraph::new(Span::styled(label, style)), rect);
        x += w + gap;
    }
}

/// Si `horizontal == true` (modo ventana estrecha), pone la portada a la izquierda y el texto a la derecha.
fn draw_inspector(f: &mut Frame, app: &mut App, area: Rect, horizontal: bool) {
    let info = app.inspector_info();

    let outer = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(BORDER_IDLE))
        .title(Span::styled(
            format!(" {} ", info.kind),
            Style::default()
                .fg(SPOTIFY_GREEN)
                .add_modifier(Modifier::BOLD),
        ));
    let raw_inner = outer.inner(area);
    f.render_widget(outer, area);

    let inner = Rect {
        x: raw_inner.x.saturating_add(1),
        y: raw_inner.y,
        width: raw_inner.width.saturating_sub(2),
        height: raw_inner.height,
    };

    let mut lines = vec![
        Line::from(Span::styled(
            info.title,
            Style::default()
                .fg(TEXT_PRIMARY)
                .add_modifier(Modifier::BOLD),
        )),
        Line::from(Span::styled(
            info.subtitle,
            Style::default()
                .fg(SPOTIFY_GREEN)
                .add_modifier(Modifier::BOLD),
        )),
    ];
    if !info.album_or_extra.is_empty() {
        lines.push(Line::from(Span::styled(
            info.album_or_extra,
            Style::default().fg(ACCENT_GOLD),
        )));
    }
    if !horizontal {
        lines.push(Line::from(""));
    }
    for m in info.meta_lines {
        lines.push(Line::from(Span::styled(m, Style::default().fg(TEXT_MUTED))));
    }

    let text_area = if horizontal && inner.width >= 24 {
        let img_w = (inner.height * 2).min(inner.width / 2).clamp(8, 20);
        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([
                Constraint::Length(img_w),
                Constraint::Length(1),
                Constraint::Min(10),
            ])
            .split(inner);

        render_cover(f, app, cols[0], info.image_url.is_some());
        cols[2]
    } else {
        let max_h = inner.height.saturating_sub(6).max(4);
        let img_height = (inner.width / 2).max(5).min(max_h);

        let sections = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(img_height),
                Constraint::Length(1),
                Constraint::Min(3),
            ])
            .split(inner);

        render_cover(f, app, sections[0], info.image_url.is_some());
        sections[2]
    };
    f.render_widget(Paragraph::new(lines).wrap(Wrap { trim: true }), text_area);
    // Read the painted spans so wrapped names remain clickable on every line.
    if matches!(info.kind.as_str(), "CANCIÓN" | "SONANDO AHORA") {
        for y in text_area.y..text_area.bottom() {
            for (color, link) in [
                (SPOTIFY_GREEN, TrackLink::Artist),
                (ACCENT_GOLD, TrackLink::Album),
            ] {
                let mut cells = (text_area.x..text_area.right())
                    .filter(|&x| f.buffer_mut()[(x, y)].fg == color);
                if let Some(x) = cells.next() {
                    let end = cells.next_back().unwrap_or(x);
                    app.areas.links.push((
                        Rect::new(x, y, end - x + 1, 1),
                        link,
                        info.kind == "SONANDO AHORA",
                    ));
                }
            }
        }
    }
}

fn render_cover(f: &mut Frame, app: &mut App, area: Rect, has_image_url: bool) {
    if area.width < 4 || area.height < 3 {
        return;
    }
    if let Some(ref mut proto) = app.current_cover_proto {
        let target_w = (area.height * 2).min(area.width);
        let pad_x = area.width.saturating_sub(target_w) / 2;
        let img_rect = Rect {
            x: area.x + pad_x,
            y: area.y,
            width: target_w,
            height: area.height,
        };
        let widget = StatefulImage::default().resize(Resize::Scale(None));
        f.render_stateful_widget(widget, img_rect, proto);
    } else {
        let placeholder_msg = if has_image_url {
            format!("{} …", SPINNER[app.spinner_tick % SPINNER.len()])
        } else {
            "\u{f0387}".to_string()
        };
        let ph = Paragraph::new(placeholder_msg)
            .alignment(Alignment::Center)
            .style(Style::default().fg(TEXT_MUTED))
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .border_type(BorderType::Rounded)
                    .border_style(Style::default().fg(BORDER_IDLE)),
            );
        f.render_widget(ph, area);
    }
}

fn draw_toolbar(f: &mut Frame, app: &mut App, area: Rect) {
    use ToolbarAction::*;
    let rows = Layout::vertical([
        Constraint::Min(0),
        Constraint::Length(1),
        Constraint::Length(1),
    ])
    .split(area);
    let bg = SURFACE_HIGHLIGHT;
    let buttons: [ButtonDef; BUTTON_COLUMNS] = [
        ("\u{f0236}", "Filtrar", "/", Filter, TEXT_PRIMARY, bg),
        ("\u{f0349}", "Buscar", "s", Search, TEXT_PRIMARY, bg),
        ("\u{f0411}", "Cola", "c", Queue, SPOTIFY_GREEN, bg),
        ("\u{f0370}", "Letras", "L", Lyrics, PROGRESS_AMBER, bg),
        ("\u{f0412}", "Añadir", "a", AddToPlaylist, SPOTIFY_GREEN, bg),
        ("\u{f0704}", "Nueva", "n", NewPlaylist, SPOTIFY_GREEN, bg),
        ("\u{f03eb}", "Editar", "e", EditPlaylist, ACCENT_GOLD, bg),
        ("\u{f09e7}", "Borrar", "d", Delete, DANGER_RED, bg),
        ("\u{f0450}", "Recarga", "r", Refresh, TEXT_MUTED, bg),
        ("\u{f02d7}", "Ayuda", "?", Help, TEXT_MUTED, bg),
    ];
    // Same horizontal extent as the inside of the player's border.
    let row = Rect {
        x: rows[1].x + 1,
        width: rows[1].width.saturating_sub(2),
        ..rows[1]
    };
    render_button_row(f, app, row, &buttons);
    if !app.status_msg.is_empty()
        && (app.status_is_error || app.status_updated.elapsed().as_secs() < 5)
    {
        let color = if app.status_is_error {
            DANGER_RED
        } else {
            TEXT_MUTED
        };
        f.render_widget(
            Paragraph::new(format!(" {}", app.status_msg)).style(Style::default().fg(color)),
            rows[2],
        );
    }
}

fn draw_docked_queue(f: &mut Frame, app: &mut App, area: Rect) {
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(BORDER_IDLE))
        .title(Span::styled(
            " \u{f0411} A continuación ",
            Style::default()
                .fg(TEXT_PRIMARY)
                .add_modifier(Modifier::BOLD),
        ));
    let inner = block.inner(area).inner(ratatui::layout::Margin::new(1, 0));
    f.render_widget(block, area);

    let muted = Style::default().fg(TEXT_MUTED);
    let notice = if app.now_playing_track().is_none() {
        Some("Sin reproducción activa")
    } else {
        match &app.queue {
            None => Some("Consultando la cola…"),
            Some(Err(e)) => Some(e.as_str()),
            Some(Ok(tracks)) if tracks.is_empty() => Some("La cola está vacía."),
            Some(Ok(_)) => None,
        }
    };
    if let Some(msg) = notice {
        f.render_widget(Paragraph::new(msg).wrap(Wrap { trim: true }).style(muted), inner);
        return;
    }
    let Some(Ok(tracks)) = &app.queue else { return };
    // Two lines per track: title and duration, then artist.
    let visible = (inner.height / 2) as usize;
    app.queue_scroll = app.queue_scroll.min(tracks.len().saturating_sub(visible));
    for (row, (i, t)) in (0u16..).zip(tracks.iter().enumerate().skip(app.queue_scroll).take(visible)) {
        let row_area = Rect {
            y: inner.y + row * 2,
            height: 2,
            ..inner
        };
        app.areas.queue_rows.push((row_area, i));
        let duration = t.duration_str();
        let [number, text, time] = Layout::horizontal([
            Constraint::Length(3),
            Constraint::Min(1),
            Constraint::Length(duration.len() as u16 + 1),
        ])
        .areas(Rect {
            height: 1,
            ..row_area
        });
        f.render_widget(Span::styled(format!("{:>2}", i + 1), muted), number);
        f.render_widget(
            Span::styled(
                truncate_cell(&sanitize_cell(&t.name), text.width as usize),
                Style::default().fg(TEXT_PRIMARY),
            ),
            text,
        );
        f.render_widget(Line::styled(duration, muted).right_aligned(), time);
        let artist = Rect {
            y: text.y + 1,
            width: text.width + time.width,
            ..text
        };
        f.render_widget(
            Span::styled(
                truncate_cell(&sanitize_cell(&t.artists_str()), artist.width as usize),
                muted,
            ),
            artist,
        );
    }
}

fn truncate_cell(text: &str, width: usize) -> String {
    if Span::raw(text).width() <= width {
        return text.to_string();
    }
    let mut out = String::new();
    for c in text.chars() {
        out.push(c);
        if Span::raw(out.as_str()).width() >= width {
            out.pop();
            break;
        }
    }
    out.truncate(out.trim_end().len());
    out.push('…');
    out
}

fn draw_playback_panel(f: &mut Frame, app: &mut App, area: Rect) {
    // The popup covers the docked queue, so only its own rows are clickable.
    app.areas.queue_rows.clear();
    let queue = matches!(app.modal, Some(Modal::Queue));
    let title = if queue {
        " Cola · A continuación "
    } else {
        " Letras sincronizadas "
    };
    let popup = centered_rect(90, 26, area);
    f.render_widget(Clear, popup);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .style(Style::default().bg(SURFACE_DARK))
        .border_style(Style::default().fg(SPOTIFY_GREEN))
        .title(title)
        .title_bottom(if queue {
            " [Enter] Reproducir · [r] Actualizar · [Esc] Cerrar "
        } else {
            " [r] Actualizar · [Esc] Cerrar "
        });
    let inner = block.inner(popup);
    f.render_widget(block, popup);
    if inner.is_empty() {
        return;
    }
    let notice = |f: &mut Frame, msg: &str| {
        f.render_widget(
            Paragraph::new(msg)
                .wrap(Wrap { trim: false })
                .alignment(Alignment::Center)
                .style(Style::default().fg(TEXT_MUTED)),
            inner,
        );
    };
    if queue {
        match &app.queue {
            None => notice(f, "Consultando la cola de Spotify…"),
            Some(Err(e)) => notice(f, e),
            Some(Ok(tracks)) if tracks.is_empty() => notice(f, "La cola está vacía."),
            Some(Ok(tracks)) => {
                let start = app.queue_cursor.saturating_sub(inner.height as usize - 1);
                for (i, t) in tracks
                    .iter()
                    .enumerate()
                    .skip(start)
                    .take(inner.height as usize)
                {
                    let rect = Rect::new(inner.x, inner.y + (i - start) as u16, inner.width, 1);
                    app.areas.queue_rows.push((rect, i));
                    let text = format!(
                        " {:>2}  {} · {}  {}",
                        i + 1,
                        sanitize_cell(&t.name),
                        sanitize_cell(&t.artists_str()),
                        t.duration_str()
                    );
                    if i == app.queue_cursor {
                        let line = Line::styled(
                            text,
                            Style::default().fg(PROGRESS_AMBER).bg(SURFACE_HIGHLIGHT),
                        );
                        draw_scrolling_line(f, line, rect, app.spinner_tick);
                    } else {
                        f.render_widget(
                            Paragraph::new(text).style(Style::default().fg(TEXT_PRIMARY)),
                            rect,
                        );
                    }
                }
            }
        }
    } else {
        match &app.lyrics {
            Err(e) => notice(f, e),
            Ok(lines) => {
                let ms = app.now_playing_progress_ms();
                let active = lines.partition_point(|(at, _)| *at <= ms).checked_sub(1);
                let mid = inner.height as usize / 2;
                let index = active.unwrap_or(0);
                for (i, (_, text)) in lines
                    .iter()
                    .enumerate()
                    .skip(index.saturating_sub(mid))
                    .take(inner.height as usize)
                {
                    let y = mid + i - index;
                    if y >= inner.height as usize {
                        break;
                    }
                    let rect = Rect::new(inner.x, inner.y + y as u16, inner.width, 1);
                    let style = if active == Some(i) {
                        Style::default()
                            .fg(PROGRESS_AMBER)
                            .add_modifier(Modifier::BOLD)
                    } else {
                        Style::default().fg(TEXT_MUTED)
                    };
                    let line = Line::styled(text.as_str(), style);
                    if line.width() > inner.width as usize && active == Some(i) {
                        draw_scrolling_line(f, line, rect, app.spinner_tick);
                    } else {
                        f.render_widget(line.centered(), rect);
                    }
                }
            }
        }
    }
}

fn draw_modal(f: &mut Frame, app: &App, modal: &Modal, area: Rect) {
    match modal {
        // Drawn by `draw` because they register click areas.
        Modal::Artists(..) | Modal::Queue | Modal::Lyrics => {}
        Modal::CreateOrEditPlaylist(form) => {
            let popup = centered_rect(58, 13, area);
            f.render_widget(Clear, popup);
            let title = if form.editing_id.is_some() {
                " Editar playlist "
            } else {
                " Nueva playlist "
            };
            let block = Block::default()
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(Style::default().fg(SPOTIFY_GREEN))
                .style(Style::default().bg(SURFACE_DARK))
                .title(Span::styled(
                    title,
                    Style::default()
                        .fg(SPOTIFY_GREEN)
                        .add_modifier(Modifier::BOLD),
                ));
            let inner = block.inner(popup);
            f.render_widget(block, popup);

            let chunks = Layout::default()
                .direction(Direction::Vertical)
                .constraints([
                    Constraint::Length(3),
                    Constraint::Length(3),
                    Constraint::Length(2),
                    Constraint::Length(2),
                ])
                .split(inner);

            let name_style = field_border(form.active_field == 0);
            let desc_style = field_border(form.active_field == 1);
            let pub_style = if form.active_field == 2 {
                Style::default()
                    .fg(SPOTIFY_GREEN)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(TEXT_PRIMARY)
            };

            let name_cursor = if form.active_field == 0 { "▌" } else { "" };
            let desc_cursor = if form.active_field == 1 { "▌" } else { "" };

            f.render_widget(
                Paragraph::new(format!("{}{}", form.name, name_cursor)).block(
                    Block::default()
                        .borders(Borders::ALL)
                        .border_style(name_style)
                        .title(" Nombre "),
                ),
                chunks[0],
            );
            f.render_widget(
                Paragraph::new(format!("{}{}", form.description, desc_cursor)).block(
                    Block::default()
                        .borders(Borders::ALL)
                        .border_style(desc_style)
                        .title(" Descripción "),
                ),
                chunks[1],
            );
            let check = if form.public {
                "[x] Pública"
            } else {
                "[ ] Privada"
            };
            f.render_widget(
                Paragraph::new(format!("  {check}  (Espacio para cambiar)")).style(pub_style),
                chunks[2],
            );
            f.render_widget(
                Paragraph::new("  [Tab] Siguiente campo · [Enter] Guardar · [Esc] Cancelar")
                    .style(Style::default().fg(TEXT_MUTED)),
                chunks[3],
            );
        }
        Modal::AddToPlaylist(state) => {
            let popup = centered_rect(62, 18, area);
            f.render_widget(Clear, popup);
            let block = Block::default()
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(Style::default().fg(SPOTIFY_GREEN))
                .style(Style::default().bg(SURFACE_DARK))
                .title(Span::styled(
                    format!(" Añadir a lista: {} ", state.label),
                    Style::default()
                        .fg(SPOTIFY_GREEN)
                        .add_modifier(Modifier::BOLD),
                ));
            let inner = block.inner(popup);
            f.render_widget(block, popup);

            let chunks = Layout::default()
                .direction(Direction::Vertical)
                .constraints([
                    Constraint::Length(3),
                    Constraint::Min(6),
                    Constraint::Length(1),
                ])
                .split(inner);

            f.render_widget(
                Paragraph::new(format!(" \u{f0349} {}▌", state.filter)).block(
                    Block::default()
                        .borders(Borders::ALL)
                        .border_style(Style::default().fg(SPOTIFY_GREEN))
                        .title(" Filtrar playlist destino "),
                ),
                chunks[0],
            );

            let q = state.filter.trim().to_lowercase();
            let mut entries = vec!["\u{f02d1} Canciones que te gustan (Me gusta)".to_string()];
            for pl in app.writable_playlists() {
                if q.is_empty() || pl.name.to_lowercase().contains(&q) {
                    entries.push(format!("\u{f0cb8} {} ({})", pl.name, pl.total_tracks()));
                }
            }

            let items: Vec<ListItem> = entries
                .iter()
                .enumerate()
                .map(|(i, name)| {
                    let style = if i == state.selected {
                        Style::default()
                            .bg(SURFACE_HIGHLIGHT)
                            .fg(SPOTIFY_GREEN)
                            .add_modifier(Modifier::BOLD)
                    } else {
                        Style::default().fg(TEXT_PRIMARY)
                    };
                    let prefix = if i == state.selected { "▸ " } else { "  " };
                    ListItem::new(format!("{prefix}{name}")).style(style)
                })
                .collect();

            f.render_widget(List::new(items), chunks[1]);
            f.render_widget(
                Paragraph::new(" [↑/↓] Elegir · [Enter] Añadir · [Esc] Cancelar")
                    .style(Style::default().fg(TEXT_MUTED)),
                chunks[2],
            );
        }
        Modal::ConfirmDelete(target) => {
            let popup = centered_rect(58, 9, area);
            f.render_widget(Clear, popup);
            let msg = match target {
                DeleteTarget::Playlist { name, .. } => {
                    format!("¿Eliminar la playlist «{name}» de tu biblioteca?")
                }
                DeleteTarget::PlaylistTrack {
                    playlist_name,
                    title,
                    ..
                } => format!("¿Quitar «{title}» de la playlist «{playlist_name}»?"),
                DeleteTarget::LikedTrack { title, .. } => {
                    format!("¿Quitar «{title}» de Canciones que te gustan?")
                }
                DeleteTarget::SavedAlbum { name, .. } => {
                    format!("¿Quitar el álbum «{name}» de tu biblioteca?")
                }
            };

            let text = vec![
                Line::from(""),
                Line::from(Span::styled(
                    msg,
                    Style::default()
                        .fg(TEXT_PRIMARY)
                        .add_modifier(Modifier::BOLD),
                )),
                Line::from(""),
                Line::from(vec![
                    Span::styled(
                        " [Enter / S] Confirmar borrado ",
                        Style::default()
                            .fg(Color::White)
                            .bg(DANGER_RED)
                            .add_modifier(Modifier::BOLD),
                    ),
                    Span::raw("   "),
                    Span::styled(
                        " [Esc / N] Cancelar ",
                        Style::default()
                            .fg(TEXT_PRIMARY)
                            .bg(SURFACE_HIGHLIGHT),
                    ),
                ]),
            ];
            let p = Paragraph::new(text)
                .alignment(Alignment::Center)
                .wrap(Wrap { trim: true })
                .block(
                    Block::default()
                        .borders(Borders::ALL)
                        .border_type(BorderType::Rounded)
                        .border_style(Style::default().fg(DANGER_RED))
                        .style(Style::default().bg(SURFACE_DARK))
                        .title(Span::styled(
                            " Confirmar borrado ",
                            Style::default().fg(DANGER_RED).add_modifier(Modifier::BOLD),
                        )),
                );
            f.render_widget(p, popup);
        }
        Modal::SearchInput(query) => {
            let popup = centered_rect(58, 7, area);
            f.render_widget(Clear, popup);
            let block = Block::default()
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(Style::default().fg(SPOTIFY_GREEN))
                .style(Style::default().bg(SURFACE_DARK))
                .title(Span::styled(
                    " Buscar en Spotify (canciones, álbumes y grupos) ",
                    Style::default()
                        .fg(SPOTIFY_GREEN)
                        .add_modifier(Modifier::BOLD),
                ));
            let inner = block.inner(popup);
            f.render_widget(block, popup);

            let chunks = Layout::default()
                .direction(Direction::Vertical)
                .constraints([Constraint::Length(3), Constraint::Length(1)])
                .split(inner);

            f.render_widget(
                Paragraph::new(format!(" \u{f0349} {query}▌")).block(
                    Block::default()
                        .borders(Borders::ALL)
                        .border_style(Style::default().fg(SPOTIFY_GREEN)),
                ),
                chunks[0],
            );
            f.render_widget(
                Paragraph::new(" [Enter] Buscar · [Esc] Cancelar")
                    .style(Style::default().fg(TEXT_MUTED)),
                chunks[1],
            );
        }
        Modal::Devices(st) => {
            let popup = centered_rect(64, 15, area);
            f.render_widget(Clear, popup);
            let block = Block::default()
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(Style::default().fg(SPOTIFY_GREEN))
                .style(Style::default().bg(SURFACE_DARK))
                .title(Span::styled(
                    " Dispositivos Spotify Connect ",
                    Style::default()
                        .fg(SPOTIFY_GREEN)
                        .add_modifier(Modifier::BOLD),
                ));
            let inner = block.inner(popup);
            f.render_widget(block, popup);

            let chunks = Layout::default()
                .direction(Direction::Vertical)
                .constraints([Constraint::Min(5), Constraint::Length(2)])
                .split(inner);

            if st.devices.is_empty() {
                let msg = Paragraph::new(
                    "\nNo hay dispositivos Connect visibles aún.\n\
                     Pulsa [a] para activar Soloist (Surco) o ejecuta `surco soloist pair`.",
                )
                .alignment(Alignment::Center)
                .wrap(Wrap { trim: true })
                .style(Style::default().fg(TEXT_MUTED));
                f.render_widget(msg, chunks[0]);
            } else {
                let items: Vec<ListItem> = st
                    .devices
                    .iter()
                    .enumerate()
                    .map(|(i, d)| {
                        let active = if d.is_active { "● " } else { "  " };
                        let vol = d
                            .volume_percent
                            .map(|v| format!(" · {v}%"))
                            .unwrap_or_default();
                        let label = format!("{active}{} ({}){vol}", d.name, d.device_type);
                        let style = if i == st.selected {
                            Style::default()
                                .bg(SURFACE_HIGHLIGHT)
                                .fg(SPOTIFY_GREEN)
                                .add_modifier(Modifier::BOLD)
                        } else if d.is_active {
                            Style::default().fg(SPOTIFY_GREEN)
                        } else {
                            Style::default().fg(TEXT_PRIMARY)
                        };
                        let prefix = if i == st.selected { "▸ " } else { "  " };
                        ListItem::new(format!("{prefix}{label}")).style(style)
                    })
                    .collect();
                f.render_widget(List::new(items), chunks[0]);
            }

            f.render_widget(
                Paragraph::new(
                    " [Enter] Usar dispositivo · [a] Activar Soloist · [Esc] Cerrar",
                )
                .style(Style::default().fg(TEXT_MUTED)),
                chunks[1],
            );
        }
        Modal::Help => {
            let popup = centered_rect(80, 28, area);
            f.render_widget(Clear, popup);
            let lines = vec![
                Line::from(Span::styled(
                    "Navegación",
                    Style::default()
                        .fg(SPOTIFY_GREEN)
                        .add_modifier(Modifier::BOLD),
                )),
                Line::from("  ↑/↓ o j/k        Mover selección (actualiza portada/info)"),
                Line::from("  Tab / ← / →      Cambiar panel o pestañas de búsqueda"),
                Line::from("  1 / 2 / 3        En búsqueda: Canciones / Álbumes / Grupos"),
                Line::from("  Enter            Abrir playlist/grupo/álbum o reproducir"),
                Line::from("  Esc              Volver atrás o limpiar filtro"),
                Line::from("  Ratón            Clic en progreso para saltar a otra posición"),
                Line::from("  i / o            Abrir artista / álbum · clic en sus nombres"),
                Line::from("  Cabeceras        Clic para ordenar · # restaura el orden"),
                Line::from("  c / L            Cola (↑/↓, Enter reproduce) / Letras LRC · r actualiza · Esc cierra"),
                Line::from(""),
                Line::from(Span::styled(
                    "Acciones de biblioteca y reproducción",
                    Style::default()
                        .fg(SPOTIFY_GREEN)
                        .add_modifier(Modifier::BOLD),
                )),
                Line::from("  /                Filtrar en vivo por canción, artista, disco o año"),
                Line::from("  n                Crear nueva playlist"),
                Line::from("  e                Editar nombre/descripción/visibilidad de playlist"),
                Line::from("  a                Añadir canción seleccionada a playlist (o guardar álbum)"),
                Line::from("  f / A            Sonando ahora: [f] a Favoritos · [A] a una playlist"),
                Line::from("  w                Ir a «Sonando ahora» (ver portada y detalles)"),
                Line::from("  Espacio / [ / ]  Play-Pause / Anterior / Siguiente pista"),
                Line::from("  z / R            Shuffle (aleatorio) · Repeat / Repeat 1 / Off"),
                Line::from("  + / -  y  D      Subir/bajar volumen · Elegir dispositivo Connect"),
                Line::from("  d / Delete       Borrar playlist o quitar canción/álbum"),
                Line::from("  s                Buscar en todo Spotify (canciones, álbumes y grupos)"),
                Line::from("  r / ? / q        Recargar biblioteca / Ayuda / Salir"),
            ];
            let p = Paragraph::new(lines).block(
                Block::default()
                    .borders(Borders::ALL)
                    .border_type(BorderType::Rounded)
                    .border_style(Style::default().fg(SPOTIFY_GREEN))
                    .style(Style::default().bg(SURFACE_DARK))
                    .title(Span::styled(
                        " Ayuda — Surco (Esc para cerrar) ",
                        Style::default()
                            .fg(SPOTIFY_GREEN)
                            .add_modifier(Modifier::BOLD),
                    )),
            );
            f.render_widget(p, popup);
        }
    }
}

fn sanitize_cell(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_control() && *c != '\u{200b}' && *c != '\u{fe0f}')
        .collect()
}

fn field_border(active: bool) -> Style {
    if active {
        Style::default().fg(SPOTIFY_GREEN)
    } else {
        Style::default().fg(BORDER_IDLE)
    }
}

fn centered_rect(width: u16, height: u16, area: Rect) -> Rect {
    let w = width.min(area.width.saturating_sub(2));
    let h = height.min(area.height.saturating_sub(2));
    Rect {
        x: area.x + (area.width.saturating_sub(w)) / 2,
        y: area.y + (area.height.saturating_sub(h)) / 2,
        width: w,
        height: h,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spotify::SpotifyClient;
    use ratatui::{Terminal, backend::TestBackend};
    use ratatui_image::picker::Picker;

    fn test_app() -> App {
        let mut app = App::new(
            SpotifyClient::new(None).unwrap(),
            tokio::sync::mpsc::unbounded_channel().0,
            Picker::from_fontsize((8, 16)),
            SoloistState::NotInstalled,
            None,
        );
        app.now_playing = Some(
            serde_json::from_value(serde_json::json!({
                "progress_ms": 60000,
                "item": {"name": "Prueba", "duration_ms": 120000}
            }))
            .unwrap(),
        );
        app
    }

    fn click(app: &mut App, rect: Rect) {
        use crossterm::event::*;
        app.handle_mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: rect.x,
            row: rect.y,
            modifiers: KeyModifiers::NONE,
        });
    }

    fn navigation_app() -> App {
        let mut app = test_app();
        app.tracks = serde_json::from_value(serde_json::json!([
            {"name":"Tema B", "artists":[{"id":"b","name":"Beta"}],"album":{"id":"bb","name":"Dos"}},
            {"name":"Tema A", "artists":[{"id":"a","name":"Alfa"}],"album":{"id":"aa","name":"Uno"}}
        ])).unwrap();
        app.now_playing.as_mut().unwrap().item = Some(app.tracks[0].clone());
        app.table_state.select(Some(1));
        app
    }

    #[tokio::test]
    async fn nested_details_restore_sorted_filtered_tracks() {
        use crossterm::event::KeyCode;
        let mut app = navigation_app();
        app.filter_query = "Tema".into();
        app.sort = Some((TrackColumn::Title, false));
        app.handle_key(KeyCode::Char('i').into());
        assert_eq!(app.current_source_key(), "artist:b");
        app.artist_albums = vec![app.now_playing_track().unwrap().album.clone().unwrap()];
        app.handle_key(KeyCode::Enter.into());
        assert_eq!(app.current_source_key(), "album:bb");
        app.handle_key(KeyCode::Esc.into());
        assert_eq!(app.current_source_key(), "artist:b");
        assert_eq!(app.artist_albums.len(), 1);
        app.handle_key(KeyCode::Esc.into());
        assert_eq!(app.table_state.selected(), Some(1));
        assert_eq!(app.filter_query, "Tema");
        assert_eq!(app.selected_track().unwrap().name, "Tema B");
        app.handle_key(KeyCode::Char('o').into());
        assert_eq!(app.current_source_key(), "album:bb");
    }

    #[tokio::test]
    async fn track_links_target_the_displayed_track() {
        let mut app = navigation_app();
        let mut terminal = Terminal::new(TestBackend::new(142, 40)).unwrap();
        terminal.draw(|frame| draw(frame, &mut app)).unwrap();
        let links = app.areas.links.clone();
        assert_eq!(links.len(), 4);
        for (rect, link, playing) in links {
            click(&mut app, rect);
            assert_eq!(
                app.current_source_key(),
                match (link, playing) {
                    (TrackLink::Artist, true) => "artist:b",
                    (TrackLink::Artist, false) => "artist:a",
                    (TrackLink::Album, true) => "album:bb",
                    (TrackLink::Album, false) => "album:aa",
                }
            );
            app.handle_key(crossterm::event::KeyCode::Esc.into());
        }
        for (column, expected) in [
            (TrackColumn::Artist, "artist:b"),
            (TrackColumn::Album, "album:bb"),
        ] {
            let mut cell = app.areas.headers.iter().find(|h| h.1 == column).unwrap().0;
            cell.y += 1;
            click(&mut app, cell);
            assert_eq!(app.current_source_key(), expected);
            app.handle_key(crossterm::event::KeyCode::Esc.into());
        }
    }

    #[tokio::test]
    async fn choose_contributing_artist_with_mouse() {
        let mut app = navigation_app();
        let other = app.tracks[0].artists[0].clone();
        app.tracks[1].artists.push(other);
        app.handle_key(crossterm::event::KeyCode::Char('i').into());
        let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
        terminal.draw(|frame| draw(frame, &mut app)).unwrap();
        let second = app.areas.artist_choices[1].0;
        click(&mut app, second);
        assert_eq!(app.current_source_key(), "artist:b");
    }

    #[test]
    fn idle_toolbar_has_room_and_click_targets_match_labels() {
        let mut app = test_app();
        app.now_playing = None;
        app.set_status("", false);
        let mut terminal = Terminal::new(TestBackend::new(142, 40)).unwrap();
        terminal.draw(|frame| draw(frame, &mut app)).unwrap();
        let buffer = terminal.backend().buffer();
        let top = app.areas.player.y;
        for y in [top - 3, top - 1, top + 2] {
            assert!((1..141).all(|x| buffer[(x, y)].symbol() == " "));
        }
        assert_eq!(app.areas.buttons.len(), 2 * BUTTON_COLUMNS);
        for (rect, _) in &app.areas.buttons {
            assert!(rect.y == top - 2 || rect.y == top + 3);
            // Every button carries a Nerd Font icon.
            assert!((rect.x..rect.right()).any(|x| {
                let symbol = buffer[(x, rect.y)].symbol();
                symbol.chars().any(|c| c >= '\u{f0000}')
            }));
        }
        assert!(app.areas.progress.is_empty());
    }

    #[test]
    fn progress_blends_from_green_through_amber_to_red() {
        assert_eq!(progress_color(0.0), SPOTIFY_GREEN);
        assert_eq!(progress_color(0.25), Color::Rgb(142, 188, 42));
        assert_eq!(progress_color(0.5), PROGRESS_AMBER);
        assert_eq!(progress_color(0.75), Color::Rgb(245, 139, 44));
        assert_eq!(progress_color(1.0), DANGER_RED);
    }

    #[test]
    fn progress_edge_fades_between_columns() {
        let mut app = test_app();
        let mut terminal = Terminal::new(TestBackend::new(140, 40)).unwrap();
        terminal.draw(|frame| draw(frame, &mut app)).unwrap();
        let bar = app.areas.progress;
        let mut previous = 0;
        for ms in [0, 250, 500, 750, 1000] {
            let item = app.now_playing.as_mut().unwrap();
            item.item.as_mut().unwrap().duration_ms = u64::from(bar.width) * 1000;
            item.progress_ms = Some(ms);
            terminal.draw(|frame| draw(frame, &mut app)).unwrap();
            let buffer = terminal.backend().buffer();
            let Color::Rgb(_, green, _) = buffer[(bar.x, bar.y)].fg else { panic!() };
            assert!(green > previous);
            previous = green;
            assert_eq!(buffer[(bar.x + 1, bar.y)].fg, BORDER_IDLE);
        }
    }

    #[test]
    fn toolbar_and_player_buttons_share_columns() {
        for width in [60, 80, 100, 120, 142, 200, 260] {
            let mut app = test_app();
            let mut terminal = Terminal::new(TestBackend::new(width, 40)).unwrap();
            terminal.draw(|frame| draw(frame, &mut app)).unwrap();
            let top = app.areas.player.y;
            let columns = |above: bool| -> Vec<_> {
                let buttons = app.areas.buttons.iter();
                buttons
                    .filter(|(r, _)| (r.y < top) == above)
                    .map(|(r, _)| (r.x, r.width))
                    .collect()
            };
            assert_eq!(columns(true).len(), BUTTON_COLUMNS, "{width}");
            assert_eq!(columns(true), columns(false), "{width}");
            let (first, last) = (columns(true)[0], columns(true)[BUTTON_COLUMNS - 1]);
            assert_eq!((first.0, last.0 + last.1), (2, width - 2));
        }
        let mut app = test_app();
        app.trigger_action(ToolbarAction::Help);
        assert!(matches!(app.modal, Some(Modal::Help)));
    }

    #[test]
    fn enlarging_the_window_fills_the_table() {
        let mut app = navigation_app();
        app.tracks = vec![app.tracks[0].clone(); 250];
        app.table_state.select(Some(249));
        for (height, offset) in [(40, 250 - 25), (80, 250 - 65)] {
            let mut terminal = Terminal::new(TestBackend::new(286, height)).unwrap();
            terminal.draw(|frame| draw(frame, &mut app)).unwrap();
            assert_eq!(app.table_state.offset(), offset);
            app.table_state.select(Some(230));
        }
    }

    #[test]
    fn docked_queue_fills_the_space_below_the_library() {
        use crossterm::event::*;
        let mut app = navigation_app();
        let mut track = app.tracks[1].clone();
        track.name = "Un título larguísimo que no cabe de ninguna manera en el panel".into();
        app.queue = Some(Ok(vec![track; 20]));
        let draw_at = |app: &mut App, w, h| {
            let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
            terminal.draw(|frame| draw(frame, app)).unwrap();
            terminal.backend().to_string()
        };
        // No room: no panel, and nothing to poll.
        for (w, h) in [(142, 60), (80, 24), (200, 20)] {
            draw_at(&mut app, w, h);
            assert!(app.areas.queue.is_empty(), "{w}x{h}");
            assert!(!app.docked_queue_needs_refresh());
        }
        let screen = draw_at(&mut app, 286, 40);
        assert!(screen.contains("A continuación") && screen.contains('…'));
        let (sidebar, queue) = (app.areas.sidebar, app.areas.queue);
        assert_eq!(sidebar.bottom(), queue.y);
        assert_eq!(queue.bottom(), app.areas.content.bottom());
        assert!(app.docked_queue_needs_refresh());

        // The wheel scrolls the queue, not the track list, and stops at the end.
        let selected = app.table_state.selected();
        for _ in 0..50 {
            app.handle_mouse(MouseEvent {
                kind: MouseEventKind::ScrollDown,
                column: queue.x + 2,
                row: queue.y + 2,
                modifiers: KeyModifiers::NONE,
            });
        }
        assert!(draw_at(&mut app, 286, 40).contains(" 20 "));
        assert_eq!(app.queue_scroll, 20 - (queue.height as usize - 2) / 2);
        assert_eq!(app.table_state.selected(), selected);

        app.now_playing = None;
        assert!(draw_at(&mut app, 286, 40).contains("Sin reproducción activa"));
        assert!(!app.docked_queue_needs_refresh());
    }

    #[tokio::test]
    async fn clicking_a_queued_track_plays_it() {
        use crossterm::event::KeyCode;
        let mut app = navigation_app();
        let queue: Vec<_> = (0..20)
            .map(|i| {
                let mut t = app.tracks[0].clone();
                t.name = format!("Pista {i}");
                t.uri = format!("spotify:track:{i}");
                t
            })
            .collect();
        app.queue = Some(Ok(queue));
        let mut terminal = Terminal::new(TestBackend::new(200, 40)).unwrap();

        // Docked: both lines of a track hit it, also after scrolling.
        app.queue_scroll = 3;
        terminal.draw(|frame| draw(frame, &mut app)).unwrap();
        let (rect, index) = app.areas.queue_rows[2];
        assert_eq!((index, rect.height), (5, 2));
        let second_line = Rect { y: rect.y + 1, ..rect };
        click(&mut app, second_line);
        assert!(app.queue_jumping && app.status_msg.contains("«Pista 5»"));
        assert!(app.modal.is_none());

        // A second click while jumping is ignored.
        let first = app.areas.queue_rows[0].0;
        click(&mut app, first);
        assert!(app.status_msg.contains("«Pista 5»"));
        app.handle_event(super::super::AppEvent::QueueJumped(Ok(None)));
        assert!(!app.queue_jumping && app.now_playing.is_some());

        // The title still opens the full view, where click and Enter play.
        let title = app.areas.queue;
        click(&mut app, title);
        assert!(matches!(app.modal, Some(Modal::Queue)));
        app.queue = Some(Ok(vec![app.tracks[0].clone(); 2]));
        if let Some(Ok(tracks)) = &mut app.queue {
            tracks[1].name = "Otra".into();
            tracks[1].uri = "spotify:track:x".into();
        }
        terminal.draw(|frame| draw(frame, &mut app)).unwrap();
        assert_eq!(app.areas.queue_rows.len(), 2);
        let row = app.areas.queue_rows[1].0;
        click(&mut app, row);
        assert!(app.status_msg.contains("«Otra»"));
        app.handle_event(super::super::AppEvent::QueueJumped(Err("x".into())));
        assert!(app.status_is_error);
        app.handle_key(KeyCode::Enter.into());
        assert!(app.status_msg.contains("«Otra»") && app.queue_jumping);
    }

    #[test]
    fn skips_follow_the_fresh_queue() {
        use super::super::skips_to;
        let track = navigation_app().tracks[0].clone();
        let queue: Vec<_> = ["a", "b", "a", "c"]
            .map(|uri| {
                let mut t = track.clone();
                t.uri = uri.into();
                t
            })
            .into();
        assert_eq!(skips_to(&queue, "c", 5), Some(4));
        assert_eq!(skips_to(&queue, "a", 0), Some(1));
        assert_eq!(skips_to(&queue, "a", 3), Some(3));
        assert_eq!(skips_to(&queue, "z", 0), None);
    }

    #[test]
    fn player_stays_at_bottom_after_resize() {
        let mut app = test_app();
        app.set_status("Aviso", true);

        for (width, height) in [(80, 24), (140, 40), (160, 40)] {
            let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
            terminal.draw(|frame| draw(frame, &mut app)).unwrap();
            let buffer = terminal.backend().buffer();
            let top = height - if height >= 30 { 6 } else { 5 };
            let bar = app.areas.progress;
            assert_eq!(app.seek_position(bar.x, bar.y), Some(0));
            assert_eq!(app.seek_position(bar.right() - 1, bar.y), Some(119999));
            assert_eq!(app.seek_position(bar.right(), bar.y), None);
            assert_eq!(app.seek_position(bar.x, bar.y - 1), None);
            assert_eq!(buffer[(0, height - 1)].symbol(), "╰");
            assert_eq!(buffer[(2, top + 2)].symbol(), "▄");
            assert_eq!(buffer[(2, top + 2)].fg, PROGRESS_AMBER);
            assert_eq!(buffer[(width / 2, top + 2)].fg, BORDER_IDLE);
            assert_eq!(buffer[(2, top - 1)].fg, DANGER_RED);
            assert!(app.areas.buttons.iter().any(|(rect, action)| {
                matches!(action, ToolbarAction::PlaybackToggle) && rect.y == height - 2
            }));
        }
    }

    #[test]
    fn header_click_sorts_filtered_tracks_and_keeps_selection() {
        let mut app = test_app();
        app.tracks = serde_json::from_value(serde_json::json!([
            {"name":"Bravo x", "duration_ms":9000},
            {"name":"Alfa x", "duration_ms":11000},
            {"name":"Otro", "duration_ms":1000}
        ]))
        .unwrap();
        app.filter_query = "x".into();
        for width in [60, 80, 140, 160] {
            let mut terminal = Terminal::new(TestBackend::new(width, 32)).unwrap();
            terminal.draw(|frame| draw(frame, &mut app)).unwrap();
            let headers = app.areas.headers.clone();
            for (rect, column) in headers {
                let initial = match column {
                    TrackColumn::Original => "#",
                    TrackColumn::Favorite => "\u{f02d1}",
                    TrackColumn::Title => "C",
                    TrackColumn::Artist => "A",
                    TrackColumn::Album => "Á",
                    TrackColumn::Year => "A",
                    TrackColumn::Duration => "D",
                };
                assert_eq!(
                    terminal.backend().buffer()[(rect.x, rect.y)].symbol(),
                    initial
                );
                app.handle_mouse(crossterm::event::MouseEvent {
                    kind: crossterm::event::MouseEventKind::Down(
                        crossterm::event::MouseButton::Left,
                    ),
                    column: rect.x,
                    row: rect.y,
                    modifiers: crossterm::event::KeyModifiers::NONE,
                });
                if column == TrackColumn::Title || column == TrackColumn::Duration {
                    let order = if column == TrackColumn::Title {
                        vec![1, 0]
                    } else {
                        vec![0, 1]
                    };
                    assert_eq!(app.filtered_track_indices(), order);
                    assert_eq!(app.selected_track().unwrap().name, "Bravo x");
                    app.sort_tracks(column);
                    assert_eq!(
                        app.filtered_track_indices(),
                        order.into_iter().rev().collect::<Vec<_>>()
                    );
                }
                app.sort_tracks(TrackColumn::Original);
                assert_eq!(app.filtered_track_indices(), vec![0, 1]);
            }
        }
    }

    #[test]
    fn long_title_scrolls_only_on_selected_row() {
        let mut app = test_app();
        let track = app.now_playing.as_mut().unwrap().item.as_mut().unwrap();
        track.name = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz".into();
        app.tracks = vec![track.clone(), track.clone()];
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
        terminal.draw(|frame| draw(frame, &mut app)).unwrap();
        let rect = app.areas.headers[2].0;
        assert_eq!(
            terminal.backend().buffer()[(rect.x, rect.y + 1)].symbol(),
            "A"
        );
        app.spinner_tick = 12;
        terminal.draw(|frame| draw(frame, &mut app)).unwrap();
        assert_eq!(
            terminal.backend().buffer()[(rect.x, rect.y + 1)].symbol(),
            "D"
        );
        assert_eq!(
            terminal.backend().buffer()[(rect.x, rect.y + 2)].symbol(),
            "A"
        );
    }

    #[test]
    fn queue_ignores_stale_results_and_scrolls() {
        let mut app = test_app();
        app.modal = Some(Modal::Queue);
        app.queue_request = 2;
        app.handle_event(super::super::AppEvent::QueueLoaded(1, Err("viejo".into())));
        assert!(app.queue.is_none());
        let track = app.now_playing_track().unwrap().clone();
        app.handle_event(super::super::AppEvent::QueueLoaded(2, Ok(vec![track; 30])));
        app.move_queue(100);
        assert_eq!(app.queue_cursor, 29);
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
        terminal.draw(|frame| draw(frame, &mut app)).unwrap();
        assert!(
            terminal
                .backend()
                .buffer()
                .content
                .iter()
                .any(|c| c.symbol() == "P" && c.fg == PROGRESS_AMBER)
        );
        app.handle_key(crossterm::event::KeyCode::Esc.into());
        assert!(app.modal.is_none());
    }

    #[test]
    fn lyrics_follow_paused_position_and_backward_seek() {
        let mut app = test_app();
        app.modal = Some(Modal::Lyrics);
        app.lyrics = Ok(vec![(1000, "α".into()), (60000, "β".into())]);
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
        for (ms, expected) in [(60000, "β"), (59999, "α")] {
            app.now_playing.as_mut().unwrap().progress_ms = Some(ms);
            terminal.draw(|frame| draw(frame, &mut app)).unwrap();
            assert!(
                terminal
                    .backend()
                    .buffer()
                    .content
                    .iter()
                    .any(|c| c.symbol() == expected && c.fg == PROGRESS_AMBER)
            );
        }
    }
}
