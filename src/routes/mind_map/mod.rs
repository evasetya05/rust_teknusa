pub mod repository;
pub mod types;

pub use repository::grant_user_mind_map_access;

use axum::extract::{Path as AxumPath, RawForm, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Json, Redirect, Response};
use axum::Form;
use sqlx::Row;
use tera::Context;

use crate::auth::{redirect_with_session, render_page, SessionContext};
use crate::models::normalize_uuid;
use crate::state::AppState;
use repository::{
    fetch_active_users, fetch_linkable_kanban_boards, fetch_linkable_kanban_tasks,
    fetch_linkable_leads, fetch_one_project, fetch_project_edges, fetch_project_nodes,
    fetch_projects_for_user, find_non_overlapping_pos, user_can_access_project,
    user_is_project_admin,
};
use types::{
    first_val, opt_i32_str, opt_i64_str, parse_multi_form, EdgeForm, MindEdgeView, MindNodeView,
    MoveNodeForm, NodeForm, QuickCreateNodeForm, RenameNodeForm,
};

pub async fn project_list(State(state): State<AppState>, session: SessionContext) -> Response {
    let user = match session.require_auth_redirect() {
        Ok(u) => u.clone(),
        Err(resp) => return resp,
    };
    let eid = session.entity_filter_id();
    let projects =
        fetch_projects_for_user(&state, eid.as_deref(), session.is_admin(), user.id).await;

    let mut ctx = Context::new();
    ctx.insert("projects", &projects);
    render_page(&state, &session, "mind_map/project_list.html", ctx)
}

pub async fn project_create_get(
    State(state): State<AppState>,
    session: SessionContext,
) -> Response {
    if let Err(resp) = session.require_auth_redirect() {
        return resp;
    }
    let mut ctx = Context::new();
    ctx.insert("is_edit", &false);
    ctx.insert(
        "default_entity_id",
        &session.entity_filter_id().unwrap_or_default(),
    );
    ctx.insert("users_list", &fetch_active_users(&state).await);
    ctx.insert("selected_users", &Vec::<i32>::new());
    render_page(&state, &session, "mind_map/project_form.html", ctx)
}

pub async fn project_create_post(
    State(state): State<AppState>,
    mut session: SessionContext,
    RawForm(raw): RawForm,
) -> Response {
    let user = match session.require_auth_redirect() {
        Ok(u) => u.clone(),
        Err(resp) => return resp,
    };
    let form = parse_multi_form(&raw);
    let name = first_val(&form, "name");
    if name.is_empty() {
        session.push_flash("error", "Nama project Mind Map wajib diisi.");
        return redirect_with_session(&state, &session.payload, "/mind_map/project/create/");
    }

    let entity_raw = first_val(&form, "entity");
    let entity_id = if entity_raw.is_empty() {
        session.entity_filter_id()
    } else {
        Some(normalize_uuid(&entity_raw))
    };
    let description = first_val(&form, "description");

    let res = crate::db::pg_query(
        "INSERT INTO mind_map_project (entity_id, name, description, created_by_id, created_at, updated_at)
         VALUES (?, ?, ?, ?, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP) RETURNING id",
    )
    .bind(entity_id)
    .bind(&name)
    .bind(&description)
    .bind(user.id)
    .fetch_one(&state.db)
    .await;

    match res {
        Ok(ok) => {
            let project_id: i64 = ok.get("id");
            let _ = crate::db::pg_query(
                "INSERT INTO mind_map_node (project_id, title, description, color, pos_x, pos_y, created_by_id, created_at, updated_at)
                 VALUES (?, ?, ?, '#2563eb', 360, 220, ?, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP)",
            )
            .bind(project_id)
            .bind(&name)
            .bind(&description)
            .bind(user.id)
            .execute(&state.db)
            .await;

            if let Some(uids) = form.get("allowed_users") {
                for raw_uid in uids {
                    if let Ok(uid) = raw_uid.trim().parse::<i32>() {
                        grant_user_mind_map_access(&state, uid, Some(project_id)).await;
                    }
                }
            }
            session.push_flash("success", "Project Mind Map berhasil dibuat.");
            redirect_with_session(
                &state,
                &session.payload,
                &format!("/mind_map/project/{}/", project_id),
            )
        }
        Err(e) => {
            session.push_flash("error", format!("Gagal membuat project Mind Map: {}", e));
            redirect_with_session(&state, &session.payload, "/mind_map/project/create/")
        }
    }
}

pub async fn project_edit_get(
    State(state): State<AppState>,
    mut session: SessionContext,
    AxumPath(pk): AxumPath<i64>,
) -> Response {
    let user = match session.require_auth_redirect() {
        Ok(u) => u.clone(),
        Err(resp) => return resp,
    };
    let Some(project) = fetch_one_project(&state, pk, session.is_admin(), user.id).await else {
        return Redirect::to("/mind_map/").into_response();
    };
    if !user_is_project_admin(&state, pk, session.is_admin(), user.id).await {
        session.push_flash(
            "error",
            "Hanya pembuat project atau admin yang dapat mengatur akses user project ini.",
        );
        return redirect_with_session(
            &state,
            &session.payload,
            &format!("/mind_map/project/{}/", pk),
        );
    }

    let selected_users: Vec<i32> = crate::db::pg_query_scalar(
        "SELECT user_id FROM mind_map_project_users WHERE project_id = ? ORDER BY user_id ASC",
    )
    .bind(pk)
    .fetch_all(&state.db)
    .await
    .unwrap_or_default();

    let mut ctx = Context::new();
    ctx.insert("is_edit", &true);
    ctx.insert("project", &project);
    ctx.insert("users_list", &fetch_active_users(&state).await);
    ctx.insert("selected_users", &selected_users);
    render_page(&state, &session, "mind_map/project_form.html", ctx)
}

pub async fn project_edit_post(
    State(state): State<AppState>,
    mut session: SessionContext,
    AxumPath(pk): AxumPath<i64>,
    RawForm(raw): RawForm,
) -> Response {
    let user = match session.require_auth_redirect() {
        Ok(u) => u.clone(),
        Err(resp) => return resp,
    };
    if fetch_one_project(&state, pk, session.is_admin(), user.id)
        .await
        .is_none()
    {
        return Redirect::to("/mind_map/").into_response();
    }
    if !user_is_project_admin(&state, pk, session.is_admin(), user.id).await {
        session.push_flash(
            "error",
            "Hanya pembuat project atau admin yang dapat mengatur akses user project ini.",
        );
        return redirect_with_session(
            &state,
            &session.payload,
            &format!("/mind_map/project/{}/", pk),
        );
    }

    let form = parse_multi_form(&raw);
    let name = first_val(&form, "name");
    if name.is_empty() {
        session.push_flash("error", "Nama project Mind Map wajib diisi.");
        return redirect_with_session(
            &state,
            &session.payload,
            &format!("/mind_map/project/{}/edit/", pk),
        );
    }

    let entity_raw = first_val(&form, "entity");
    let entity_id = if entity_raw.is_empty() {
        session.entity_filter_id()
    } else {
        Some(normalize_uuid(&entity_raw))
    };
    let description = first_val(&form, "description");

    let _ = crate::db::pg_query(
        "UPDATE mind_map_project
         SET entity_id = ?, name = ?, description = ?, updated_at = CURRENT_TIMESTAMP
         WHERE id = ?",
    )
    .bind(entity_id)
    .bind(&name)
    .bind(&description)
    .bind(pk)
    .execute(&state.db)
    .await;

    let _ = crate::db::pg_query("DELETE FROM mind_map_project_users WHERE project_id = ?")
        .bind(pk)
        .execute(&state.db)
        .await;
    if let Some(uids) = form.get("allowed_users") {
        for raw_uid in uids {
            if let Ok(uid) = raw_uid.trim().parse::<i32>() {
                grant_user_mind_map_access(&state, uid, Some(pk)).await;
            }
        }
    }

    session.push_flash(
        "success",
        "Pengaturan project Mind Map & hak akses user berhasil disimpan.",
    );
    redirect_with_session(
        &state,
        &session.payload,
        &format!("/mind_map/project/{}/", pk),
    )
}

pub async fn project_delete_post(
    State(state): State<AppState>,
    mut session: SessionContext,
    AxumPath(pk): AxumPath<i64>,
) -> Response {
    let user = match session.require_auth_redirect() {
        Ok(u) => u.clone(),
        Err(resp) => return resp,
    };
    if !user_is_project_admin(&state, pk, session.is_admin(), user.id).await {
        session.push_flash("error", "Hanya admin project yang dapat menghapus project.");
        return redirect_with_session(&state, &session.payload, "/mind_map/");
    }

    let _ = crate::db::pg_query("DELETE FROM mind_map_project WHERE id = ?")
        .bind(pk)
        .execute(&state.db)
        .await;
    session.push_flash("success", "Project Mind Map berhasil dihapus.");
    redirect_with_session(&state, &session.payload, "/mind_map/")
}

pub async fn project_detail(
    State(state): State<AppState>,
    mut session: SessionContext,
    AxumPath(pk): AxumPath<i64>,
) -> Response {
    let user = match session.require_auth_redirect() {
        Ok(u) => u.clone(),
        Err(resp) => return resp,
    };
    let is_admin = session.is_admin();
    let Some(project) = fetch_one_project(&state, pk, is_admin, user.id).await else {
        return Redirect::to("/mind_map/").into_response();
    };
    if !user_can_access_project(&state, pk, is_admin, user.id).await {
        session.push_flash("error", "Anda tidak memiliki akses ke project Mind Map ini.");
        return redirect_with_session(&state, &session.payload, "/mind_map/");
    }

    let nodes = fetch_project_nodes(&state, pk).await;
    let edges = fetch_project_edges(&state, pk).await;

    let scope_eid = project
        .entity_id
        .clone()
        .or_else(|| session.entity_filter_id());
    let kanban_boards =
        fetch_linkable_kanban_boards(&state, scope_eid.as_deref(), is_admin, user.id).await;
    let kanban_tasks =
        fetch_linkable_kanban_tasks(&state, scope_eid.as_deref(), is_admin, user.id).await;
    let leads_list = fetch_linkable_leads(&state, scope_eid.as_deref(), is_admin, user.id).await;

    let mut ctx = Context::new();
    ctx.insert("project", &project);
    ctx.insert("nodes", &nodes);
    ctx.insert("edges", &edges);
    ctx.insert("nodes_json", &serde_json::to_string(&nodes).unwrap_or_else(|_| "[]".to_string()));
    ctx.insert("edges_json", &serde_json::to_string(&edges).unwrap_or_else(|_| "[]".to_string()));
    ctx.insert("kanban_boards", &kanban_boards);
    ctx.insert("kanban_tasks", &kanban_tasks);
    ctx.insert("leads_list", &leads_list);
    render_page(&state, &session, "mind_map/project_detail.html", ctx)
}

pub async fn node_create_post(
    State(state): State<AppState>,
    mut session: SessionContext,
    AxumPath(project_id): AxumPath<i64>,
    Form(form): Form<NodeForm>,
) -> Response {
    let user = match session.require_auth_redirect() {
        Ok(u) => u.clone(),
        Err(resp) => return resp,
    };
    if !user_can_access_project(&state, project_id, session.is_admin(), user.id).await {
        session.push_flash("error", "Anda tidak memiliki akses ke project Mind Map ini.");
        return redirect_with_session(&state, &session.payload, "/mind_map/");
    }

    let title = form.title.trim();
    if title.is_empty() {
        session.push_flash("error", "Judul Mind tidak boleh kosong.");
        return redirect_with_session(
            &state,
            &session.payload,
            &format!("/mind_map/project/{}/", project_id),
        );
    }

    let color = if form.color.trim().is_empty() {
        "#3b82f6"
    } else {
        form.color.trim()
    };

    let existing_nodes = fetch_project_nodes(&state, project_id).await;
    let existing_coords: Vec<(i32, i32)> =
        existing_nodes.iter().map(|n| (n.pos_x, n.pos_y)).collect();
    let connect_src_id = opt_i64_str(&form.connect_from_node_id);

    let (pref_x, pref_y) = if let (Some(px), Some(py)) = (opt_i32_str(&form.pos_x), opt_i32_str(&form.pos_y)) {
        (px, py)
    } else if let Some(src_id) = connect_src_id {
        if let Some(parent) = existing_nodes.iter().find(|n| n.id == src_id) {
            (parent.pos_x + 280, parent.pos_y)
        } else {
            (120 + ((existing_nodes.len() as i32 % 4) * 270), 100 + ((existing_nodes.len() as i32 / 4) * 145))
        }
    } else if let Some(last) = existing_nodes.last() {
        (last.pos_x + 280, last.pos_y)
    } else {
        (120, 120)
    };
    let (pos_x, pos_y) = find_non_overlapping_pos(&existing_coords, pref_x, pref_y);

    let board_id = opt_i64_str(&form.kanban_board_id);
    let task_id = opt_i64_str(&form.kanban_task_id);
    let lead_id = opt_i64_str(&form.lead_id);

    let res = crate::db::pg_query(
        "INSERT INTO mind_map_node
         (project_id, title, description, color, pos_x, pos_y, kanban_board_id, kanban_task_id, lead_id, created_by_id, created_at, updated_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP) RETURNING id",
    )
    .bind(project_id)
    .bind(title)
    .bind(form.description.trim())
    .bind(color)
    .bind(pos_x)
    .bind(pos_y)
    .bind(board_id)
    .bind(task_id)
    .bind(lead_id)
    .bind(user.id)
    .fetch_one(&state.db)
    .await;

    if let Ok(ok) = res {
        let new_node_id: i64 = ok.get("id");
        if let Some(src_id) = connect_src_id {
            if src_id != new_node_id {
                let _ = crate::db::pg_query(
                    "INSERT INTO mind_map_edge (project_id, source_node_id, target_node_id, label, color, created_at)
                     VALUES (?, ?, ?, ?, '#64748b', CURRENT_TIMESTAMP) ON CONFLICT DO NOTHING",
                )
                .bind(project_id)
                .bind(src_id)
                .bind(new_node_id)
                .bind(form.connector_label.trim())
                .execute(&state.db)
                .await;
            }
        }
        let _ = crate::db::pg_query(
            "UPDATE mind_map_project SET updated_at = CURRENT_TIMESTAMP WHERE id = ?",
        )
        .bind(project_id)
        .execute(&state.db)
        .await;
        session.push_flash("success", "Mind baru berhasil ditambahkan.");
    } else {
        session.push_flash("error", "Gagal menambahkan Mind.");
    }

    redirect_with_session(
        &state,
        &session.payload,
        &format!("/mind_map/project/{}/", project_id),
    )
}

pub async fn node_quick_create_post(
    State(state): State<AppState>,
    session: SessionContext,
    AxumPath(project_id): AxumPath<i64>,
    Form(form): Form<QuickCreateNodeForm>,
) -> Response {
    let Some(user) = session.user.as_ref() else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({ "ok": false, "error": "Unauthorized" })),
        )
            .into_response();
    };
    if !user_can_access_project(&state, project_id, session.is_admin(), user.id).await {
        return (
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({ "ok": false, "error": "Forbidden" })),
        )
            .into_response();
    }

    let existing_nodes = fetch_project_nodes(&state, project_id).await;
    let existing_coords: Vec<(i32, i32)> =
        existing_nodes.iter().map(|n| (n.pos_x, n.pos_y)).collect();

    let sibling_node = opt_i64_str(&form.sibling_node_id)
        .and_then(|sid| existing_nodes.iter().find(|n| n.id == sid));

    let resolved_parent_id: Option<i64> = if let Some(pid) = opt_i64_str(&form.parent_node_id) {
        Some(pid)
    } else if let Some(sib) = sibling_node {
        let parent_from_edge: Option<i64> = crate::db::pg_query_scalar(
            "SELECT source_node_id FROM mind_map_edge WHERE project_id = ? AND target_node_id = ? ORDER BY id ASC LIMIT 1",
        )
        .bind(project_id)
        .bind(sib.id)
        .fetch_optional(&state.db)
        .await
        .unwrap_or(None);
        parent_from_edge.or(Some(sib.id))
    } else {
        existing_nodes.first().map(|n| n.id)
    };

    let (pref_x, pref_y) = if let Some(sib) = sibling_node {
        if resolved_parent_id == Some(sib.id) {
            (sib.pos_x + 280, sib.pos_y)
        } else {
            (sib.pos_x, sib.pos_y + 140)
        }
    } else if let Some(pid) = resolved_parent_id {
        if let Some(pnode) = existing_nodes.iter().find(|n| n.id == pid) {
            (pnode.pos_x + 280, pnode.pos_y)
        } else {
            (200, 180)
        }
    } else {
        (200, 180)
    };

    let (pos_x, pos_y) = find_non_overlapping_pos(&existing_coords, pref_x, pref_y);
    let title = if form.title.trim().is_empty() {
        "Mind Baru".to_string()
    } else {
        form.title.trim().to_string()
    };
    let color = if !form.color.trim().is_empty() {
        form.color.trim().to_string()
    } else if let Some(sib) = sibling_node {
        sib.color.clone()
    } else {
        "#3b82f6".to_string()
    };

    let res = crate::db::pg_query(
        "INSERT INTO mind_map_node
         (project_id, title, description, color, pos_x, pos_y, created_by_id, created_at, updated_at)
         VALUES (?, ?, '', ?, ?, ?, ?, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP) RETURNING id",
    )
    .bind(project_id)
    .bind(&title)
    .bind(&color)
    .bind(pos_x)
    .bind(pos_y)
    .bind(user.id)
    .fetch_one(&state.db)
    .await;

    let Ok(ok) = res else {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "ok": false, "error": "Gagal membuat Mind baru" })),
        )
            .into_response();
    };
    let new_node_id: i64 = ok.get("id");

    let mut created_edge: Option<MindEdgeView> = None;
    if let Some(src_id) = resolved_parent_id {
        if src_id != new_node_id {
            let edge_res = crate::db::pg_query(
                "INSERT INTO mind_map_edge (project_id, source_node_id, target_node_id, label, color, created_at)
                 VALUES (?, ?, ?, '', '#64748b', CURRENT_TIMESTAMP)
                 ON CONFLICT (source_node_id, target_node_id) DO NOTHING
                 RETURNING id",
            )
            .bind(project_id)
            .bind(src_id)
            .bind(new_node_id)
            .fetch_optional(&state.db)
            .await
            .unwrap_or(None);

            if let Some(er) = edge_res {
                let src_title = existing_nodes
                    .iter()
                    .find(|n| n.id == src_id)
                    .map(|n| n.title.clone())
                    .unwrap_or_default();
                created_edge = Some(MindEdgeView {
                    id: er.get("id"),
                    project_id,
                    source_node_id: src_id,
                    source_title: src_title,
                    target_node_id: new_node_id,
                    target_title: title.clone(),
                    label: String::new(),
                    color: "#64748b".to_string(),
                });
            }
        }
    }

    let _ = crate::db::pg_query(
        "UPDATE mind_map_project SET updated_at = CURRENT_TIMESTAMP WHERE id = ?",
    )
    .bind(project_id)
    .execute(&state.db)
    .await;

    let created_node = MindNodeView {
        id: new_node_id,
        project_id,
        title,
        description: String::new(),
        color,
        pos_x,
        pos_y,
        kanban_board_id: None,
        kanban_board_name: String::new(),
        kanban_task_id: None,
        kanban_task_title: String::new(),
        kanban_task_board_id: None,
        lead_id: None,
        lead_name: String::new(),
        lead_company: String::new(),
    };

    Json(serde_json::json!({
        "ok": true,
        "node": created_node,
        "edge": created_edge,
        "parent_node_id": resolved_parent_id,
    }))
    .into_response()
}

pub async fn node_rename_post(
    State(state): State<AppState>,
    session: SessionContext,
    AxumPath(node_id): AxumPath<i64>,
    Form(form): Form<RenameNodeForm>,
) -> Response {
    let Some(user) = session.user.as_ref() else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({ "ok": false })),
        )
            .into_response();
    };
    let project_id: Option<i64> =
        crate::db::pg_query_scalar("SELECT project_id FROM mind_map_node WHERE id = ? LIMIT 1")
            .bind(node_id)
            .fetch_optional(&state.db)
            .await
            .unwrap_or(None);

    let Some(pid) = project_id else {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "ok": false })),
        )
            .into_response();
    };
    if !user_can_access_project(&state, pid, session.is_admin(), user.id).await {
        return (
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({ "ok": false })),
        )
            .into_response();
    }

    let title = form.title.trim();
    if title.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "ok": false, "error": "Judul tidak boleh kosong" })),
        )
            .into_response();
    }

    let _ = crate::db::pg_query(
        "UPDATE mind_map_node SET title = ?, updated_at = CURRENT_TIMESTAMP WHERE id = ?",
    )
    .bind(title)
    .bind(node_id)
    .execute(&state.db)
    .await;

    Json(serde_json::json!({ "ok": true, "title": title })).into_response()
}

pub async fn node_edit_post(
    State(state): State<AppState>,
    mut session: SessionContext,
    AxumPath(node_id): AxumPath<i64>,
    Form(form): Form<NodeForm>,
) -> Response {
    let user = match session.require_auth_redirect() {
        Ok(u) => u.clone(),
        Err(resp) => return resp,
    };
    let project_id: Option<i64> =
        crate::db::pg_query_scalar("SELECT project_id FROM mind_map_node WHERE id = ? LIMIT 1")
            .bind(node_id)
            .fetch_optional(&state.db)
            .await
            .unwrap_or(None);

    let Some(pid) = project_id else {
        return Redirect::to("/mind_map/").into_response();
    };
    if !user_can_access_project(&state, pid, session.is_admin(), user.id).await {
        return Redirect::to("/mind_map/").into_response();
    }

    let title = form.title.trim();
    if title.is_empty() {
        session.push_flash("error", "Judul Mind tidak boleh kosong.");
        return redirect_with_session(
            &state,
            &session.payload,
            &format!("/mind_map/project/{}/", pid),
        );
    }

    let color = if form.color.trim().is_empty() {
        "#3b82f6"
    } else {
        form.color.trim()
    };
    let board_id = opt_i64_str(&form.kanban_board_id);
    let task_id = opt_i64_str(&form.kanban_task_id);
    let lead_id = opt_i64_str(&form.lead_id);

    let _ = crate::db::pg_query(
        "UPDATE mind_map_node
         SET title = ?, description = ?, color = ?, kanban_board_id = ?, kanban_task_id = ?, lead_id = ?, updated_at = CURRENT_TIMESTAMP
         WHERE id = ?",
    )
    .bind(title)
    .bind(form.description.trim())
    .bind(color)
    .bind(board_id)
    .bind(task_id)
    .bind(lead_id)
    .bind(node_id)
    .execute(&state.db)
    .await;

    let _ = crate::db::pg_query(
        "UPDATE mind_map_project SET updated_at = CURRENT_TIMESTAMP WHERE id = ?",
    )
    .bind(pid)
    .execute(&state.db)
    .await;

    session.push_flash("success", "Mind & tautan berhasil diperbarui.");
    redirect_with_session(
        &state,
        &session.payload,
        &format!("/mind_map/project/{}/", pid),
    )
}

pub async fn node_move_post(
    State(state): State<AppState>,
    session: SessionContext,
    AxumPath(node_id): AxumPath<i64>,
    Form(form): Form<MoveNodeForm>,
) -> Response {
    let Some(user) = session.user.as_ref() else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({ "ok": false })),
        )
            .into_response();
    };
    let project_id: Option<i64> =
        crate::db::pg_query_scalar("SELECT project_id FROM mind_map_node WHERE id = ? LIMIT 1")
            .bind(node_id)
            .fetch_optional(&state.db)
            .await
            .unwrap_or(None);

    let Some(pid) = project_id else {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "ok": false })),
        )
            .into_response();
    };
    if !user_can_access_project(&state, pid, session.is_admin(), user.id).await {
        return (
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({ "ok": false })),
        )
            .into_response();
    }

    let pos_x = opt_i32_str(&form.pos_x).unwrap_or(10).max(10);
    let pos_y = opt_i32_str(&form.pos_y).unwrap_or(10).max(10);
    let _ = crate::db::pg_query(
        "UPDATE mind_map_node SET pos_x = ?, pos_y = ?, updated_at = CURRENT_TIMESTAMP WHERE id = ?",
    )
    .bind(pos_x)
    .bind(pos_y)
    .bind(node_id)
    .execute(&state.db)
    .await;

    Json(serde_json::json!({ "ok": true })).into_response()
}

pub async fn node_delete_post(
    State(state): State<AppState>,
    mut session: SessionContext,
    AxumPath(node_id): AxumPath<i64>,
) -> Response {
    let user = match session.require_auth_redirect() {
        Ok(u) => u.clone(),
        Err(resp) => return resp,
    };
    let project_id: Option<i64> =
        crate::db::pg_query_scalar("SELECT project_id FROM mind_map_node WHERE id = ? LIMIT 1")
            .bind(node_id)
            .fetch_optional(&state.db)
            .await
            .unwrap_or(None);

    let Some(pid) = project_id else {
        return Redirect::to("/mind_map/").into_response();
    };
    if !user_can_access_project(&state, pid, session.is_admin(), user.id).await {
        return Redirect::to("/mind_map/").into_response();
    }

    let _ = crate::db::pg_query("DELETE FROM mind_map_node WHERE id = ?")
        .bind(node_id)
        .execute(&state.db)
        .await;
    session.push_flash("success", "Mind berhasil dihapus.");
    redirect_with_session(
        &state,
        &session.payload,
        &format!("/mind_map/project/{}/", pid),
    )
}

pub async fn edge_create_post(
    State(state): State<AppState>,
    mut session: SessionContext,
    AxumPath(project_id): AxumPath<i64>,
    Form(form): Form<EdgeForm>,
) -> Response {
    let user = match session.require_auth_redirect() {
        Ok(u) => u.clone(),
        Err(resp) => return resp,
    };
    if !user_can_access_project(&state, project_id, session.is_admin(), user.id).await {
        return Redirect::to("/mind_map/").into_response();
    }
    let (Some(src_id), Some(tgt_id)) = (
        opt_i64_str(&form.source_node_id),
        opt_i64_str(&form.target_node_id),
    ) else {
        session.push_flash("error", "Mind asal dan Mind tujuan wajib dipilih.");
        return redirect_with_session(
            &state,
            &session.payload,
            &format!("/mind_map/project/{}/", project_id),
        );
    };
    if src_id == tgt_id {
        session.push_flash("error", "Mind asal dan Mind tujuan tidak boleh sama.");
        return redirect_with_session(
            &state,
            &session.payload,
            &format!("/mind_map/project/{}/", project_id),
        );
    }

    let color = if form.color.trim().is_empty() {
        "#64748b"
    } else {
        form.color.trim()
    };

    let _ = crate::db::pg_query(
        "INSERT INTO mind_map_edge (project_id, source_node_id, target_node_id, label, color, created_at)
         VALUES (?, ?, ?, ?, ?, CURRENT_TIMESTAMP)
         ON CONFLICT (source_node_id, target_node_id) DO UPDATE
         SET label = EXCLUDED.label, color = EXCLUDED.color",
    )
    .bind(project_id)
    .bind(src_id)
    .bind(tgt_id)
    .bind(form.label.trim())
    .bind(color)
    .execute(&state.db)
    .await;

    session.push_flash("success", "Konektor antar Mind berhasil disimpan.");
    redirect_with_session(
        &state,
        &session.payload,
        &format!("/mind_map/project/{}/", project_id),
    )
}

pub async fn edge_edit_post(
    State(state): State<AppState>,
    mut session: SessionContext,
    AxumPath(edge_id): AxumPath<i64>,
    Form(form): Form<EdgeForm>,
) -> Response {
    let user = match session.require_auth_redirect() {
        Ok(u) => u.clone(),
        Err(resp) => return resp,
    };
    let project_id: Option<i64> =
        crate::db::pg_query_scalar("SELECT project_id FROM mind_map_edge WHERE id = ? LIMIT 1")
            .bind(edge_id)
            .fetch_optional(&state.db)
            .await
            .unwrap_or(None);

    let Some(pid) = project_id else {
        return Redirect::to("/mind_map/").into_response();
    };
    if !user_can_access_project(&state, pid, session.is_admin(), user.id).await {
        return Redirect::to("/mind_map/").into_response();
    }
    let (Some(src_id), Some(tgt_id)) = (
        opt_i64_str(&form.source_node_id),
        opt_i64_str(&form.target_node_id),
    ) else {
        session.push_flash("error", "Mind asal dan Mind tujuan wajib dipilih.");
        return redirect_with_session(
            &state,
            &session.payload,
            &format!("/mind_map/project/{}/", pid),
        );
    };
    if src_id == tgt_id {
        session.push_flash("error", "Mind asal dan Mind tujuan tidak boleh sama.");
        return redirect_with_session(
            &state,
            &session.payload,
            &format!("/mind_map/project/{}/", pid),
        );
    }

    let color = if form.color.trim().is_empty() {
        "#64748b"
    } else {
        form.color.trim()
    };

    let _ = crate::db::pg_query(
        "UPDATE mind_map_edge
         SET source_node_id = ?, target_node_id = ?, label = ?, color = ?
         WHERE id = ?",
    )
    .bind(src_id)
    .bind(tgt_id)
    .bind(form.label.trim())
    .bind(color)
    .bind(edge_id)
    .execute(&state.db)
    .await;

    session.push_flash("success", "Konektor berhasil diperbarui.");
    redirect_with_session(
        &state,
        &session.payload,
        &format!("/mind_map/project/{}/", pid),
    )
}

pub async fn edge_delete_post(
    State(state): State<AppState>,
    mut session: SessionContext,
    AxumPath(edge_id): AxumPath<i64>,
) -> Response {
    let user = match session.require_auth_redirect() {
        Ok(u) => u.clone(),
        Err(resp) => return resp,
    };
    let project_id: Option<i64> =
        crate::db::pg_query_scalar("SELECT project_id FROM mind_map_edge WHERE id = ? LIMIT 1")
            .bind(edge_id)
            .fetch_optional(&state.db)
            .await
            .unwrap_or(None);

    let Some(pid) = project_id else {
        return Redirect::to("/mind_map/").into_response();
    };
    if !user_can_access_project(&state, pid, session.is_admin(), user.id).await {
        return Redirect::to("/mind_map/").into_response();
    }

    let _ = crate::db::pg_query("DELETE FROM mind_map_edge WHERE id = ?")
        .bind(edge_id)
        .execute(&state.db)
        .await;

    session.push_flash("success", "Konektor berhasil dihapus.");
    redirect_with_session(
        &state,
        &session.payload,
        &format!("/mind_map/project/{}/", pid),
    )
}
