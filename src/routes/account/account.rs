use std::collections::HashMap;

use axum::extract::{Path as AxumPath, RawForm, State};
use axum::response::{IntoResponse, Redirect, Response};
use axum::Form;
use serde::{Deserialize, Serialize};
use sqlx::Row;
use tera::Context;

use crate::auth::{
    hash_django_password, redirect_with_session, render_page, verify_django_password,
    SessionContext, ALL_APP_CHOICES,
};
use crate::models::{normalize_uuid, Entity, OptionItem, User, UserView};
use crate::state::AppState;

#[derive(Deserialize)]
pub struct ChangePasswordForm {
    pub old_password: String,
    pub new_password1: String,
    pub new_password2: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct UserRowWithAccess {
    pub user: UserView,
    pub apps: Vec<String>,
    pub entities: Vec<String>,
    pub tasks_count: i64,
    pub lead_batches_count: i64,
}

#[derive(Clone, Debug, Serialize)]
pub struct KanbanTaskChoice {
    pub id: i64,
    pub title: String,
    pub board_name: String,
    pub entity_name: String,
    pub column_name: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct LeadBatchChoice {
    pub id: i64,
    pub name: String,
    pub entity_name: String,
    pub lead_count: i64,
}

fn app_choice_options() -> Vec<OptionItem> {
    ALL_APP_CHOICES
        .iter()
        .map(|(k, v)| OptionItem {
            value: (*k).to_string(),
            label: (*v).to_string(),
        })
        .collect()
}

async fn load_all_entities(state: &AppState) -> Vec<Entity> {
    crate::db::pg_query_as::<Entity>(
        "SELECT id, parent_id, name, code, description, email, phone, logo, is_active, created_at, updated_at
         FROM entity_entity WHERE is_active = 1 ORDER BY name ASC",
    )
    .fetch_all(&state.db)
    .await
    .unwrap_or_default()
}

async fn load_all_kanban_tasks(state: &AppState) -> Vec<KanbanTaskChoice> {
    let rows = crate::db::pg_query(
        "SELECT t.id, t.title, c.name AS col_name, b.name AS board_name, e.name AS entity_name
         FROM kanban_task t
         JOIN kanban_column c ON c.id = t.column_id
         JOIN kanban_board b ON b.id = c.board_id
         LEFT JOIN entity_entity e ON e.id = b.entity_id
         ORDER BY e.name ASC, b.name ASC, c.position ASC, t.title ASC",
    )
    .fetch_all(&state.db)
    .await
    .unwrap_or_default();

    rows.into_iter()
        .map(|r| KanbanTaskChoice {
            id: r.get("id"),
            title: r.get("title"),
            board_name: r.get("board_name"),
            entity_name: r
                .get::<Option<String>, _>("entity_name")
                .unwrap_or_else(|| "Umum".to_string()),
            column_name: r.get("col_name"),
        })
        .collect()
}

async fn load_all_lead_batches(state: &AppState) -> Vec<LeadBatchChoice> {
    let rows = crate::db::pg_query(
        "SELECT b.id, b.name, e.name AS entity_name,
                (SELECT COUNT(*) FROM leads_lead l WHERE l.batch_id = b.id) AS lead_count
         FROM leads_batch b
         LEFT JOIN entity_entity e ON e.id = b.entity_id
         ORDER BY e.name ASC, b.created_at DESC, b.name ASC",
    )
    .fetch_all(&state.db)
    .await
    .unwrap_or_default();

    rows.into_iter()
        .map(|r| LeadBatchChoice {
            id: r.get("id"),
            name: r.get("name"),
            entity_name: r
                .get::<Option<String>, _>("entity_name")
                .unwrap_or_else(|| "Umum".to_string()),
            lead_count: r.try_get("lead_count").unwrap_or(0),
        })
        .collect()
}

fn parse_multi_form(raw: &[u8]) -> HashMap<String, Vec<String>> {
    let mut map: HashMap<String, Vec<String>> = HashMap::new();
    for pair in String::from_utf8_lossy(raw).split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        let kd = urlencoding::decode(&k.replace('+', " "))
            .unwrap_or_else(|_| k.into())
            .into_owned();
        let vd = urlencoding::decode(&v.replace('+', " "))
            .unwrap_or_else(|_| v.into())
            .into_owned();
        map.entry(kd).or_default().push(vd);
    }
    map
}

fn first_val(map: &HashMap<String, Vec<String>>, key: &str) -> String {
    map.get(key)
        .and_then(|v| v.first())
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

async fn sync_user_permissions(
    state: &AppState,
    user_id: i32,
    form: &HashMap<String, Vec<String>>,
) {
    let _ = crate::db::pg_query("DELETE FROM auth_user_app_access WHERE user_id = ?")
        .bind(user_id)
        .execute(&state.db)
        .await;
    if let Some(apps) = form.get("apps") {
        for app_raw in apps {
            let app = app_raw.trim();
            if ALL_APP_CHOICES.iter().any(|(k, _)| *k == app) {
                let _ = crate::db::pg_query(
                    "INSERT INTO auth_user_app_access (user_id, app_name) VALUES (?, ?) ON CONFLICT DO NOTHING",
                )
                .bind(user_id)
                .bind(app)
                .execute(&state.db)
                .await;
            }
        }
    }

    let _ = crate::db::pg_query("DELETE FROM auth_user_entity_access WHERE user_id = ?")
        .bind(user_id)
        .execute(&state.db)
        .await;
    if let Some(ents) = form.get("entities") {
        for ent_raw in ents {
            let eid = normalize_uuid(ent_raw);
            if !eid.is_empty() {
                let _ = crate::db::pg_query(
                    "INSERT INTO auth_user_entity_access (user_id, entity_id) VALUES (?, ?) ON CONFLICT DO NOTHING",
                )
                .bind(user_id)
                .bind(&eid)
                .execute(&state.db)
                .await;
            }
        }
    }

    let _ = crate::db::pg_query("DELETE FROM kanban_task_assignees WHERE user_id = ?")
        .bind(user_id)
        .execute(&state.db)
        .await;
    if let Some(tasks) = form.get("kanban_tasks") {
        for t_raw in tasks {
            if let Ok(tid) = t_raw.trim().parse::<i64>() {
                let _ = crate::db::pg_query(
                    "INSERT INTO kanban_task_assignees (task_id, user_id) VALUES (?, ?) ON CONFLICT DO NOTHING",
                )
                .bind(tid)
                .bind(user_id)
                .execute(&state.db)
                .await;
            }
        }
    }

    let _ = crate::db::pg_query("DELETE FROM leads_batch_users WHERE user_id = ?")
        .bind(user_id)
        .execute(&state.db)
        .await;
    if let Some(batches) = form.get("lead_batches") {
        for b_raw in batches {
            if let Ok(bid) = b_raw.trim().parse::<i64>() {
                let _ = crate::db::pg_query(
                    "INSERT INTO leads_batch_users (batch_id, user_id) VALUES (?, ?) ON CONFLICT DO NOTHING",
                )
                .bind(bid)
                .bind(user_id)
                .execute(&state.db)
                .await;
            }
        }
    }
}

pub async fn user_list(State(state): State<AppState>, session: SessionContext) -> Response {
    if let Err(resp) = session.require_admin_or_403() {
        return resp;
    }

    let raw_users = crate::db::pg_query_as::<User>(
        "SELECT id, password, last_login, is_superuser, username, first_name, last_name, email, is_staff, is_active, date_joined
         FROM auth_user ORDER BY id ASC",
    )
    .fetch_all(&state.db)
    .await
    .unwrap_or_default();

    let mut users_with_access = Vec::new();
    for u in &raw_users {
        let uv = UserView::from(u);
        let apps: Vec<String> = crate::db::pg_query_scalar(
            "SELECT app_name FROM auth_user_app_access WHERE user_id = ? ORDER BY app_name ASC",
        )
        .bind(u.id)
        .fetch_all(&state.db)
        .await
        .unwrap_or_default();

        let entities: Vec<String> = crate::db::pg_query_scalar(
            "SELECT e.name FROM auth_user_entity_access a JOIN entity_entity e ON e.id = a.entity_id WHERE a.user_id = ? ORDER BY e.name ASC",
        )
        .bind(u.id)
        .fetch_all(&state.db)
        .await
        .unwrap_or_default();

        let tasks_count: i64 = crate::db::pg_query_scalar(
            "SELECT COUNT(*) FROM kanban_task_assignees WHERE user_id = ?",
        )
        .bind(u.id)
        .fetch_one(&state.db)
        .await
        .unwrap_or(0);

        let lead_batches_count: i64 = crate::db::pg_query_scalar(
            "SELECT COUNT(*) FROM leads_batch_users WHERE user_id = ?",
        )
        .bind(u.id)
        .fetch_one(&state.db)
        .await
        .unwrap_or(0);

        users_with_access.push(UserRowWithAccess {
            user: uv,
            apps,
            entities,
            tasks_count,
            lead_batches_count,
        });
    }

    let mut ctx = Context::new();
    ctx.insert("users_list", &users_with_access);
    render_page(&state, &session, "account/user_list.html", ctx)
}

pub async fn user_create_get(State(state): State<AppState>, session: SessionContext) -> Response {
    if let Err(resp) = session.require_admin_or_403() {
        return resp;
    }
    let mut ctx = Context::new();
    ctx.insert("app_choices", &app_choice_options());
    ctx.insert("all_entities", &load_all_entities(&state).await);
    ctx.insert("all_kanban_tasks", &load_all_kanban_tasks(&state).await);
    ctx.insert("all_lead_batches", &load_all_lead_batches(&state).await);
    render_page(&state, &session, "account/user_form.html", ctx)
}

pub async fn user_create_post(
    State(state): State<AppState>,
    mut session: SessionContext,
    RawForm(raw): RawForm,
) -> Response {
    if let Err(resp) = session.require_admin_or_403() {
        return resp;
    }

    let form = parse_multi_form(&raw);
    let username = first_val(&form, "username");
    let email = first_val(&form, "email");
    let first_name = first_val(&form, "first_name");
    let last_name = first_val(&form, "last_name");
    let password1 = first_val(&form, "password1");
    let password2 = first_val(&form, "password2");

    let mut ctx = Context::new();
    ctx.insert("form_username", &username);
    ctx.insert("form_email", &email);
    ctx.insert("form_first_name", &first_name);
    ctx.insert("form_last_name", &last_name);
    ctx.insert("app_choices", &app_choice_options());
    ctx.insert("all_entities", &load_all_entities(&state).await);
    ctx.insert("all_kanban_tasks", &load_all_kanban_tasks(&state).await);
    ctx.insert("all_lead_batches", &load_all_lead_batches(&state).await);

    if username.is_empty() || password1.is_empty() {
        ctx.insert("error", "Username dan password wajib diisi.");
        return render_page(&state, &session, "account/user_form.html", ctx);
    }
    if password1 != password2 {
        ctx.insert("error", "Konfirmasi password tidak cocok.");
        return render_page(&state, &session, "account/user_form.html", ctx);
    }

    let existing: Option<(i32,)> =
        crate::db::pg_query_as("SELECT id FROM auth_user WHERE username = ? LIMIT 1")
            .bind(&username)
            .fetch_optional(&state.db)
            .await
            .unwrap_or(None);

    if existing.is_some() {
        ctx.insert("error", "Username sudah digunakan.");
        return render_page(&state, &session, "account/user_form.html", ctx);
    }

    let is_superuser = form.contains_key("is_superuser");
    let is_staff = is_superuser || form.contains_key("is_staff");
    let is_active = form.contains_key("is_active");
    let hashed = hash_django_password(&password1);

    let res = crate::db::pg_query(
        "INSERT INTO auth_user (password, is_superuser, username, first_name, last_name, email, is_staff, is_active, date_joined)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, CURRENT_TIMESTAMP) RETURNING id",
    )
    .bind(hashed)
    .bind(is_superuser)
    .bind(&username)
    .bind(&first_name)
    .bind(&last_name)
    .bind(&email)
    .bind(is_staff)
    .bind(is_active)
    .fetch_one(&state.db)
    .await;

    match res {
        Ok(ok) => {
            let new_uid: i32 = ok.get("id");
            sync_user_permissions(&state, new_uid, &form).await;
            session.push_flash(
                "success",
                format!("User '{}' beserta hak aksesnya berhasil ditambahkan!", username),
            );
            redirect_with_session(&state, &session.payload, "/account/users/")
        }
        Err(e) => {
            ctx.insert("error", &format!("Gagal menyimpan user: {}", e));
            render_page(&state, &session, "account/user_form.html", ctx)
        }
    }
}

pub async fn user_edit_get(
    State(state): State<AppState>,
    session: SessionContext,
    AxumPath(pk): AxumPath<i32>,
) -> Response {
    if let Err(resp) = session.require_admin_or_403() {
        return resp;
    }

    let target_user = crate::db::pg_query_as::<User>(
        "SELECT id, password, last_login, is_superuser, username, first_name, last_name, email, is_staff, is_active, date_joined
         FROM auth_user WHERE id = ? LIMIT 1",
    )
    .bind(pk)
    .fetch_optional(&state.db)
    .await
    .unwrap_or(None);

    let Some(u) = target_user else {
        return Redirect::to("/account/users/").into_response();
    };

    let selected_apps: Vec<String> = crate::db::pg_query_scalar(
        "SELECT app_name FROM auth_user_app_access WHERE user_id = ?",
    )
    .bind(pk)
    .fetch_all(&state.db)
    .await
    .unwrap_or_default();

    let selected_entities: Vec<String> = crate::db::pg_query_scalar(
        "SELECT entity_id FROM auth_user_entity_access WHERE user_id = ?",
    )
    .bind(pk)
    .fetch_all(&state.db)
    .await
    .unwrap_or_default()
    .into_iter()
    .map(|id: String| normalize_uuid(&id))
    .collect();

    let selected_tasks: Vec<i64> = crate::db::pg_query_scalar(
        "SELECT task_id FROM kanban_task_assignees WHERE user_id = ?",
    )
    .bind(pk)
    .fetch_all(&state.db)
    .await
    .unwrap_or_default();

    let selected_lead_batches: Vec<i64> = crate::db::pg_query_scalar(
        "SELECT batch_id FROM leads_batch_users WHERE user_id = ?",
    )
    .bind(pk)
    .fetch_all(&state.db)
    .await
    .unwrap_or_default();

    let mut ctx = Context::new();
    ctx.insert("target_user", &UserView::from(&u));
    ctx.insert("app_choices", &app_choice_options());
    ctx.insert("all_entities", &load_all_entities(&state).await);
    ctx.insert("all_kanban_tasks", &load_all_kanban_tasks(&state).await);
    ctx.insert("all_lead_batches", &load_all_lead_batches(&state).await);
    ctx.insert("selected_apps", &selected_apps);
    ctx.insert("selected_entities", &selected_entities);
    ctx.insert("selected_tasks", &selected_tasks);
    ctx.insert("selected_lead_batches", &selected_lead_batches);
    render_page(&state, &session, "account/user_edit.html", ctx)
}

pub async fn user_edit_post(
    State(state): State<AppState>,
    mut session: SessionContext,
    AxumPath(pk): AxumPath<i32>,
    RawForm(raw): RawForm,
) -> Response {
    if let Err(resp) = session.require_admin_or_403() {
        return resp;
    }

    let target_user = crate::db::pg_query_as::<User>(
        "SELECT id, password, last_login, is_superuser, username, first_name, last_name, email, is_staff, is_active, date_joined
         FROM auth_user WHERE id = ? LIMIT 1",
    )
    .bind(pk)
    .fetch_optional(&state.db)
    .await
    .unwrap_or(None);

    let Some(u) = target_user else {
        return Redirect::to("/account/users/").into_response();
    };

    let form = parse_multi_form(&raw);
    let is_superuser = form.contains_key("is_superuser");
    let is_staff = is_superuser || form.contains_key("is_staff");
    let is_active = form.contains_key("is_active");

    let pw1 = first_val(&form, "new_password1");
    let pw2 = first_val(&form, "new_password2");

    if !pw1.is_empty() || !pw2.is_empty() {
        if pw1 != pw2 {
            let mut ctx = Context::new();
            ctx.insert("target_user", &UserView::from(&u));
            ctx.insert("app_choices", &app_choice_options());
            ctx.insert("all_entities", &load_all_entities(&state).await);
            ctx.insert("all_kanban_tasks", &load_all_kanban_tasks(&state).await);
            ctx.insert("all_lead_batches", &load_all_lead_batches(&state).await);
            ctx.insert("selected_apps", &form.get("apps").cloned().unwrap_or_default());
            ctx.insert("selected_entities", &form.get("entities").cloned().unwrap_or_default());
            ctx.insert(
                "selected_tasks",
                &form
                    .get("kanban_tasks")
                    .cloned()
                    .unwrap_or_default()
                    .into_iter()
                    .filter_map(|s| s.parse::<i64>().ok())
                    .collect::<Vec<_>>(),
            );
            ctx.insert(
                "selected_lead_batches",
                &form
                    .get("lead_batches")
                    .cloned()
                    .unwrap_or_default()
                    .into_iter()
                    .filter_map(|s| s.parse::<i64>().ok())
                    .collect::<Vec<_>>(),
            );
            ctx.insert("error", "Konfirmasi password baru tidak cocok.");
            return render_page(&state, &session, "account/user_edit.html", ctx);
        }
        let hashed = hash_django_password(&pw1);
        let _ = crate::db::pg_query(
            "UPDATE auth_user SET password = ?, is_superuser = ?, is_staff = ?, is_active = ? WHERE id = ?",
        )
        .bind(hashed)
        .bind(is_superuser)
        .bind(is_staff)
        .bind(is_active)
        .bind(pk)
        .execute(&state.db)
        .await;
    } else {
        let _ = crate::db::pg_query(
            "UPDATE auth_user SET is_superuser = ?, is_staff = ?, is_active = ? WHERE id = ?",
        )
        .bind(is_superuser)
        .bind(is_staff)
        .bind(is_active)
        .bind(pk)
        .execute(&state.db)
        .await;
    }

    sync_user_permissions(&state, pk, &form).await;

    session.push_flash(
        "success",
        format!(
            "Hak akses, entity, task Kanban & pengaturan user '{}' berhasil diperbarui.",
            u.username
        ),
    );
    redirect_with_session(&state, &session.payload, "/account/users/")
}

pub async fn change_password_get(
    State(state): State<AppState>,
    session: SessionContext,
) -> Response {
    if let Err(resp) = session.require_auth_redirect() {
        return resp;
    }
    render_page(&state, &session, "account/change_password.html", Context::new())
}

pub async fn change_password_post(
    State(state): State<AppState>,
    mut session: SessionContext,
    Form(form): Form<ChangePasswordForm>,
) -> Response {
    let user = match session.require_auth_redirect() {
        Ok(u) => u.clone(),
        Err(resp) => return resp,
    };

    let mut ctx = Context::new();
    if !verify_django_password(&form.old_password, &user.password) {
        ctx.insert("error", "Password lama yang Anda masukkan salah.");
        return render_page(&state, &session, "account/change_password.html", ctx);
    }

    let pw1 = form.new_password1.trim();
    let pw2 = form.new_password2.trim();
    if pw1.is_empty() {
        ctx.insert("error", "Password baru tidak boleh kosong.");
        return render_page(&state, &session, "account/change_password.html", ctx);
    }
    if pw1 != pw2 {
        ctx.insert("error", "Konfirmasi password baru tidak cocok.");
        return render_page(&state, &session, "account/change_password.html", ctx);
    }

    let hashed = hash_django_password(pw1);
    let _ = crate::db::pg_query("UPDATE auth_user SET password = ? WHERE id = ?")
        .bind(hashed)
        .bind(user.id)
        .execute(&state.db)
        .await;

    session.push_flash("success", "Password Anda berhasil diperbarui!");
    redirect_with_session(&state, &session.payload, "/account/password/")
}
