use std::collections::HashMap;

use axum::extract::{Path as AxumPath, Query, State};
use axum::response::Response;
use chrono::{Datelike, Duration, NaiveDate, Utc};
use serde::Serialize;
use sqlx::Row;
use tera::Context;

use crate::auth::{render_page, SessionContext};
use crate::state::AppState;
use super::repository::fetch_boards;
use super::types::CalendarQuery;

pub const MAX_VISIBLE_PER_DAY: usize = 4;

#[derive(Clone, Debug)]
pub struct CalTaskInput {
    pub id: i64,
    pub title: String,
    pub priority: String,
    pub completed: bool,
    pub start_date: Option<NaiveDate>,
    pub due_date: Option<NaiveDate>,
    pub board_name: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct CalTaskItem {
    pub id: i64,
    pub title: String,
    pub priority: String,
    pub completed: bool,
    pub overdue: bool,
    pub is_start: bool,
    pub is_end: bool,
    pub board_name: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct CalDayCell {
    pub date_iso: String,
    pub date_label: String,
    pub day_num: u32,
    pub in_month: bool,
    pub is_today: bool,
    pub tasks: Vec<CalTaskItem>,
    pub more: usize,
}

pub fn parse_month(value: Option<&str>, today: NaiveDate) -> (i32, u32) {
    if let Some(raw) = value {
        if let Some((ys, ms)) = raw.trim().split_once('-') {
            if let (Ok(y), Ok(m)) = (ys.parse::<i32>(), ms.parse::<u32>()) {
                if NaiveDate::from_ymd_opt(y, m, 1).is_some() {
                    return (y, m);
                }
            }
        }
    }
    (today.year(), today.month())
}

pub fn shift_month(year: i32, month: u32, delta: i32) -> (i32, u32) {
    let index = year * 12 + (month as i32 - 1) + delta;
    let ny = index.div_euclid(12);
    let nm = (index.rem_euclid(12) + 1) as u32;
    (ny, nm)
}

pub fn month_weeks(year: i32, month: u32) -> Vec<Vec<NaiveDate>> {
    let first = NaiveDate::from_ymd_opt(year, month, 1).unwrap();
    let offset_from_mon = first.weekday().num_days_from_monday() as i64;
    let grid_start = first - Duration::days(offset_from_mon);

    let (ny, nm) = shift_month(year, month, 1);
    let last_of_month = NaiveDate::from_ymd_opt(ny, nm, 1).unwrap() - Duration::days(1);
    let offset_to_sun = (6 - last_of_month.weekday().num_days_from_monday()) as i64;
    let grid_end = last_of_month + Duration::days(offset_to_sun);

    let mut weeks = Vec::new();
    let mut cur = grid_start;
    while cur <= grid_end {
        let mut week = Vec::with_capacity(7);
        for _ in 0..7 {
            week.push(cur);
            cur += Duration::days(1);
        }
        weeks.push(week);
    }
    weeks
}

pub fn grid_range(year: i32, month: u32) -> (NaiveDate, NaiveDate) {
    let weeks = month_weeks(year, month);
    (weeks[0][0], weeks.last().unwrap()[6])
}

pub fn task_span(
    start: Option<NaiveDate>,
    due: Option<NaiveDate>,
) -> Option<(NaiveDate, NaiveDate)> {
    match (start, due) {
        (None, None) => None,
        (Some(s), None) => Some((s, s)),
        (None, Some(e)) => Some((e, e)),
        (Some(s), Some(e)) => {
            if s > e {
                Some((e, s))
            } else {
                Some((s, e))
            }
        }
    }
}

pub fn build_month_grid(
    year: i32,
    month: u32,
    tasks: &[CalTaskInput],
    today: NaiveDate,
) -> Vec<Vec<CalDayCell>> {
    let weeks = month_weeks(year, month);
    let grid_start = weeks[0][0];
    let grid_end = weeks.last().unwrap()[6];

    let mut by_day: HashMap<NaiveDate, Vec<CalTaskItem>> = HashMap::new();
    for task in tasks {
        let Some((start, end)) = task_span(task.start_date, task.due_date) else {
            continue;
        };
        if end < grid_start || start > grid_end {
            continue;
        }
        let mut day = start.max(grid_start);
        let last = end.min(grid_end);
        let overdue = !task.completed && task.due_date.map(|d| d < today).unwrap_or(false);
        while day <= last {
            by_day.entry(day).or_default().push(CalTaskItem {
                id: task.id,
                title: task.title.clone(),
                priority: task.priority.clone(),
                completed: task.completed,
                overdue,
                is_start: day == start,
                is_end: day == end,
                board_name: task.board_name.clone(),
            });
            day += Duration::days(1);
        }
    }

    weeks
        .into_iter()
        .map(|week| {
            week.into_iter()
                .map(|day| {
                    let mut items = by_day.remove(&day).unwrap_or_default();
                    items.sort_by(|a, b| {
                        a.completed
                            .cmp(&b.completed)
                            .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
                    });
                    let total = items.len();
                    let visible: Vec<CalTaskItem> =
                        items.into_iter().take(MAX_VISIBLE_PER_DAY).collect();
                    CalDayCell {
                        date_iso: day.format("%Y-%m-%d").to_string(),
                        date_label: day.format("%d %b").to_string(),
                        day_num: day.day(),
                        in_month: day.month() == month,
                        is_today: day == today,
                        tasks: visible,
                        more: total.saturating_sub(MAX_VISIBLE_PER_DAY),
                    }
                })
                .collect()
        })
        .collect()
}

pub async fn kanban_calendar(
    State(state): State<AppState>,
    session: SessionContext,
    Query(q): Query<CalendarQuery>,
) -> Response {
    if let Err(resp) = session.require_auth_redirect() {
        return resp;
    }
    let board_id = q.board.as_deref().and_then(|s| s.parse::<i64>().ok());
    render_calendar_view(&state, &session, q.month.as_deref(), board_id).await
}

pub async fn board_calendar(
    State(state): State<AppState>,
    session: SessionContext,
    AxumPath(pk): AxumPath<i64>,
    Query(q): Query<CalendarQuery>,
) -> Response {
    if let Err(resp) = session.require_auth_redirect() {
        return resp;
    }
    render_calendar_view(&state, &session, q.month.as_deref(), Some(pk)).await
}

async fn render_calendar_view(
    state: &AppState,
    session: &SessionContext,
    month_param: Option<&str>,
    selected_board_id: Option<i64>,
) -> Response {
    let today = Utc::now().date_naive();
    let (year, month) = parse_month(month_param, today);
    let (grid_start, grid_end) = grid_range(year, month);
    let (prev_y, prev_m) = shift_month(year, month, -1);
    let (next_y, next_m) = shift_month(year, month, 1);

    let eid = session.entity_filter_id();
    let boards = fetch_boards(state, eid.as_deref()).await;
    let selected_board = selected_board_id
        .and_then(|bid| boards.iter().find(|b| b.id == bid).cloned());

    let scope_ids: Vec<i64> = if let Some(ref sb) = selected_board {
        vec![sb.id]
    } else {
        boards.iter().map(|b| b.id).collect()
    };

    let mut cal_tasks = Vec::new();
    let mut no_date_count = 0i64;

    if !scope_ids.is_empty() {
        let is_admin = session.is_admin();
        let uid = session.user.as_ref().map(|u| u.id).unwrap_or(0);
        let user_filter = if is_admin {
            String::new()
        } else {
            format!(
                " AND (t.created_by_id = {} OR EXISTS (SELECT 1 FROM kanban_task_assignees ka WHERE ka.task_id = t.id AND ka.user_id = {}))",
                uid, uid
            )
        };
        let placeholders = scope_ids.iter().map(|_| "?").collect::<Vec<_>>().join(",");
        let nd_sql = format!(
            "SELECT COUNT(*) FROM kanban_task t
             JOIN kanban_column c ON c.id = t.column_id
             WHERE c.board_id IN ({}) AND t.completed = 0 AND t.start_date IS NULL AND t.due_date IS NULL{}",
            placeholders, user_filter
        );
        let mut q_nd = crate::db::pg_query(&nd_sql);
        for id in &scope_ids {
            q_nd = q_nd.bind(id);
        }
        no_date_count = q_nd
            .fetch_one(&state.db)
            .await
            .map(|r| r.try_get::<i64, _>(0).unwrap_or(0))
            .unwrap_or(0);

        let t_sql = format!(
            "SELECT t.id, t.title, t.priority, t.completed, t.start_date, t.due_date, b.name AS board_name
             FROM kanban_task t
             JOIN kanban_column c ON c.id = t.column_id
             JOIN kanban_board b ON b.id = c.board_id
             WHERE c.board_id IN ({})
               AND NOT (t.start_date IS NULL AND t.due_date IS NULL)
               AND (t.start_date <= ? OR t.start_date IS NULL)
               AND (t.due_date >= ? OR t.due_date IS NULL){}",
            placeholders, user_filter
        );
        let mut q_t = crate::db::pg_query(&t_sql);
        for id in &scope_ids {
            q_t = q_t.bind(id);
        }
        q_t = q_t.bind(grid_end).bind(grid_start);

        for r in q_t.fetch_all(&state.db).await.unwrap_or_default() {
            cal_tasks.push(CalTaskInput {
                id: r.get("id"),
                title: r.get("title"),
                priority: r.get("priority"),
                completed: r.get("completed"),
                start_date: r.get("start_date"),
                due_date: r.get("due_date"),
                board_name: r.get("board_name"),
            });
        }
    }

    let weeks = build_month_grid(year, month, &cal_tasks, today);
    let month_date = NaiveDate::from_ymd_opt(year, month, 1).unwrap();

    let mut ctx = Context::new();
    ctx.insert("boards", &boards);
    ctx.insert("selected_board", &selected_board);
    ctx.insert("weeks", &weeks);
    ctx.insert("month_label", &month_date.format("%B %Y").to_string());
    ctx.insert("current_month_val", &format!("{:04}-{:02}", year, month));
    ctx.insert("prev_month", &format!("{:04}-{:02}", prev_y, prev_m));
    ctx.insert("next_month", &format!("{:04}-{:02}", next_y, next_m));
    ctx.insert("today_month", &today.format("%Y-%m").to_string());
    ctx.insert("weekdays", &["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"]);
    ctx.insert("no_date_count", &no_date_count);
    render_page(state, session, "kanban/board_calendar.html", ctx)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_and_shift_month() {
        let today = NaiveDate::from_ymd_opt(2026, 5, 15).unwrap();
        assert_eq!(parse_month(Some("2026-11"), today), (2026, 11));
        assert_eq!(parse_month(Some("bad"), today), (2026, 5));
        assert_eq!(shift_month(2026, 1, -1), (2025, 12));
        assert_eq!(shift_month(2026, 12, 1), (2027, 1));
    }

    #[test]
    fn test_build_month_grid_spans_and_overdue() {
        let today = NaiveDate::from_ymd_opt(2026, 5, 10).unwrap();
        let tasks = vec![
            CalTaskInput {
                id: 1,
                title: "Multi-day task".to_string(),
                priority: "high".to_string(),
                completed: false,
                start_date: NaiveDate::from_ymd_opt(2026, 5, 8),
                due_date: NaiveDate::from_ymd_opt(2026, 5, 9),
                board_name: "Ops".to_string(),
            },
            CalTaskInput {
                id: 2,
                title: "No date".to_string(),
                priority: "low".to_string(),
                completed: false,
                start_date: None,
                due_date: None,
                board_name: "Ops".to_string(),
            },
        ];
        let weeks = build_month_grid(2026, 5, &tasks, today);
        assert!(!weeks.is_empty());
        let may8 = weeks
            .iter()
            .flatten()
            .find(|d| d.date_iso == "2026-05-08")
            .unwrap();
        assert_eq!(may8.tasks.len(), 1);
        assert!(may8.tasks[0].is_start);
        assert!(!may8.tasks[0].is_end);
        assert!(may8.tasks[0].overdue);
    }
}

