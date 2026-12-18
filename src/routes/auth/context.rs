use std::collections::HashSet;

use axum::async_trait;
use axum::extract::FromRequestParts;
use axum::http::header::SET_COOKIE;
use axum::http::request::Parts;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{Html, IntoResponse, Redirect, Response};
use tera::Context;

use crate::models::{
    normalize_uuid, Entity, EntityView, FlashMessage, SidebarGroup, SidebarItem, User, UserView,
};
use crate::state::AppState;
use super::session::{
    build_session_cookie_header, decode_session_cookie, extract_cookie_value, SessionPayload,
    SESSION_COOKIE_NAME,
};

pub const ALL_APP_CHOICES: &[(&str, &str)] = &[
    ("leads", "Leads & Lead Calendar"),
    ("lean", "Lean Innovation"),
    ("ledger", "Accounting & Ledger"),
    ("post_media", "Post Media"),
    ("kanban", "Kanban & Kanban Calendar"),
    ("gantt", "Gantt Chart"),
    ("mind_map", "Mind Map"),
    ("inventory", "Inventory & Katalog Harga"),
];

pub fn required_app_for_path(path: &str) -> Option<&'static str> {
    if path.starts_with("/leads") {
        Some("leads")
    } else if path.starts_with("/lean") {
        Some("lean")
    } else if path.starts_with("/ledger") {
        Some("ledger")
    } else if path.starts_with("/post_media") {
        Some("post_media")
    } else if path.starts_with("/kanban") {
        Some("kanban")
    } else if path.starts_with("/gantt") {
        Some("gantt")
    } else if path.starts_with("/mind_map") {
        Some("mind_map")
    } else if path.starts_with("/inventory") {
        Some("inventory")
    } else if path.starts_with("/entity") && path != "/entity/select/" {
        Some("entity")
    } else if path.starts_with("/agent") {
        Some("agent")
    } else {
        None
    }
}

#[derive(Clone, Debug)]
pub struct SessionContext {
    pub payload: SessionPayload,
    pub user: Option<User>,
    pub user_view: Option<UserView>,
    pub entities: Vec<EntityView>,
    pub current_entity: Option<EntityView>,
    pub current_entity_id: String,
    pub allowed_apps: HashSet<String>,
    pub allowed_entity_ids: Vec<String>,
    pub sidebar_menu: Vec<SidebarGroup>,
    pub current_path: String,
    pub flashes: Vec<FlashMessage>,
}

impl SessionContext {
    pub fn is_authenticated(&self) -> bool {
        self.user.is_some()
    }

    pub fn is_admin(&self) -> bool {
        self.user.as_ref().map(|u| u.is_admin()).unwrap_or(false)
    }

    pub fn has_app_access(&self, app_key: &str) -> bool {
        if self.is_admin() {
            return true;
        }
        self.allowed_apps.contains(app_key)
    }

    pub fn entity_filter_id(&self) -> Option<String> {
        if let Some(ce) = &self.current_entity {
            return Some(ce.id.clone());
        }
        if !self.is_admin() {
            // Non-admin cannot view across unassigned entities; fallback to their first allowed entity or a sentinel
            return Some(
                self.allowed_entity_ids
                    .first()
                    .cloned()
                    .unwrap_or_else(|| "__none__".to_string()),
            );
        }
        None
    }

    pub fn require_auth_redirect(&self) -> Result<&User, Response> {
        let u = match &self.user {
            Some(u) => u,
            None => {
                let target = format!("/login/?next={}", urlencoding::encode(&self.current_path));
                return Err(Redirect::to(&target).into_response());
            }
        };

        if !u.is_admin() {
            if let Some(app_key) = required_app_for_path(&self.current_path) {
                if !self.allowed_apps.contains(app_key) {
                    return Err((
                        StatusCode::FORBIDDEN,
                        Html("<h1>403 Forbidden</h1><p>Anda tidak memiliki hak akses untuk membuka modul/aplikasi ini. Hubungi Administrator.</p><p><a href=\"/dashboard/\">← Kembali ke Dashboard</a></p>"),
                    )
                        .into_response());
                }
            }
        }
        Ok(u)
    }

    pub fn require_admin_or_403(&self) -> Result<&User, Response> {
        let user = self.require_auth_redirect()?;
        if !user.is_admin() {
            return Err((
                StatusCode::FORBIDDEN,
                Html("<h1>403 Forbidden</h1><p>Akses terbatas hanya untuk administrator.</p>"),
            )
                .into_response());
        }
        Ok(user)
    }

    pub fn push_flash(&mut self, level: &str, text: impl Into<String>) {
        self.payload.flashes.push(FlashMessage {
            level: level.to_string(),
            text: text.into(),
        });
    }

    pub fn apply_to_tera(&self, ctx: &mut Context) {
        if let Some(uv) = &self.user_view {
            ctx.insert("user", uv);
        } else {
            ctx.insert(
                "user",
                &serde_json::json!({
                    "is_authenticated": false,
                    "is_admin": false,
                    "username": "",
                    "full_name": "",
                }),
            );
        }
        let mut allowed_map = serde_json::Map::new();
        for (k, _) in ALL_APP_CHOICES {
            allowed_map.insert((*k).to_string(), serde_json::Value::Bool(self.has_app_access(k)));
        }
        ctx.insert("allowed_apps_map", &allowed_map);
        ctx.insert("entities", &self.entities);
        if let Some(ce) = &self.current_entity {
            ctx.insert("current_entity", ce);
        } else {
            ctx.insert("current_entity", &Option::<EntityView>::None);
        }
        ctx.insert("current_entity_id", &self.current_entity_id);
        ctx.insert("sidebar_menu", &self.sidebar_menu);
        ctx.insert("messages", &self.flashes);
        ctx.insert("current_path", &self.current_path);
    }
}

#[async_trait]
impl FromRequestParts<AppState> for SessionContext {
    type Rejection = (StatusCode, String);

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let current_path = parts.uri.path().to_string();
        let mut payload = extract_cookie_value(&parts.headers, SESSION_COOKIE_NAME)
            .and_then(|raw| decode_session_cookie(&state.config.secret_key, &raw))
            .unwrap_or_default();

        let user = if let Some(uid) = payload.user_id {
            crate::db::pg_query_as::<User>(
                "SELECT id, password, last_login, is_superuser, username, first_name, last_name, email, is_staff, is_active, date_joined
                 FROM auth_user WHERE id = ? AND is_active = 1 LIMIT 1",
            )
            .bind(uid)
            .fetch_optional(&state.db)
            .await
            .unwrap_or(None)
        } else {
            None
        };

        if user.is_none() {
            payload.user_id = None;
        }

        let is_admin = user.as_ref().map(|u| u.is_admin()).unwrap_or(false);
        let user_view = user.as_ref().map(UserView::from);

        let mut allowed_apps: HashSet<String> = HashSet::new();
        let mut allowed_entity_ids: Vec<String> = Vec::new();

        if let Some(ref u) = user {
            if is_admin {
                for (k, _) in ALL_APP_CHOICES {
                    allowed_apps.insert((*k).to_string());
                }
                allowed_apps.insert("entity".to_string());
                allowed_apps.insert("agent".to_string());
            } else {
                let apps: Vec<String> = crate::db::pg_query_scalar(
                    "SELECT app_name FROM auth_user_app_access WHERE user_id = ?",
                )
                .bind(u.id)
                .fetch_all(&state.db)
                .await
                .unwrap_or_default();
                for a in apps {
                    allowed_apps.insert(a);
                }

                let ents: Vec<String> = crate::db::pg_query_scalar(
                    "SELECT entity_id FROM auth_user_entity_access WHERE user_id = ?",
                )
                .bind(u.id)
                .fetch_all(&state.db)
                .await
                .unwrap_or_default();
                allowed_entity_ids = ents.into_iter().map(|id| normalize_uuid(&id)).collect();
            }
        }

        let raw_entities = if user.is_some() {
            let all = crate::db::pg_query_as::<Entity>(
                "SELECT id, parent_id, name, code, description, email, phone, logo, is_active, created_at, updated_at
                 FROM entity_entity WHERE is_active = 1 ORDER BY name ASC",
            )
            .fetch_all(&state.db)
            .await
            .unwrap_or_default();

            if is_admin {
                all
            } else {
                all.into_iter()
                    .filter(|e| allowed_entity_ids.contains(&normalize_uuid(&e.id)))
                    .collect()
            }
        } else {
            Vec::new()
        };

        let entities: Vec<EntityView> = raw_entities
            .iter()
            .map(|e| EntityView::from_entity(e, None))
            .collect();

        let mut current_entity_id = payload.current_entity_id.clone();
        if current_entity_id.is_empty() {
            current_entity_id = "all".to_string();
        }
        let mut current_entity = None;
        if current_entity_id != "all" {
            let norm = normalize_uuid(&current_entity_id);
            current_entity = entities
                .iter()
                .find(|e| normalize_uuid(&e.id) == norm)
                .cloned();
            if current_entity.is_none() {
                current_entity_id = "all".to_string();
            } else {
                current_entity_id = current_entity.as_ref().unwrap().id.clone();
            }
        }
        if !is_admin && current_entity.is_none() {
            if let Some(first_ent) = entities.first() {
                current_entity = Some(first_ent.clone());
                current_entity_id = first_ent.id.clone();
            }
        }
        payload.current_entity_id = current_entity_id.clone();

        let flashes = payload.flashes.clone();
        let sidebar_menu = build_sidebar_menu(&current_path, is_admin, &allowed_apps);

        Ok(SessionContext {
            payload,
            user,
            user_view,
            entities,
            current_entity,
            current_entity_id,
            allowed_apps,
            allowed_entity_ids,
            sidebar_menu,
            current_path,
            flashes,
        })
    }
}

pub fn build_sidebar_menu(
    path: &str,
    is_admin: bool,
    allowed_apps: &HashSet<String>,
) -> Vec<SidebarGroup> {
    let mut groups = Vec::new();

    if is_admin {
        groups.push(SidebarGroup {
            section: "Perusahaan Aktif".to_string(),
            items: vec![SidebarItem {
                title: "Kelola Perusahaan".to_string(),
                icon: "fas fa-building".to_string(),
                url: "/entity/".to_string(),
                active: path.starts_with("/entity"),
                indent: false,
                class: "text-primary fw-bold".to_string(),
            }],
        });
    }

    let mut app_items = vec![SidebarItem {
        title: "Dashboard".to_string(),
        icon: "fas fa-tachometer-alt".to_string(),
        url: "/dashboard/".to_string(),
        active: path == "/dashboard/" || path == "/dashboard",
        indent: false,
        class: String::new(),
    }];

    if is_admin || allowed_apps.contains("leads") {
        app_items.push(SidebarItem {
            title: "Leads".to_string(),
            icon: "fas fa-user-plus".to_string(),
            url: "/leads/".to_string(),
            active: path.contains("leads") && !path.contains("leads/calendar") && !path.contains("leads/batches"),
            indent: false,
            class: String::new(),
        });
        app_items.push(SidebarItem {
            title: "Batch Leads".to_string(),
            icon: "fas fa-layer-group".to_string(),
            url: "/leads/batches/".to_string(),
            active: path.contains("leads/batches"),
            indent: true,
            class: String::new(),
        });
        app_items.push(SidebarItem {
            title: "Lead Calendar".to_string(),
            icon: "fas fa-calendar-alt".to_string(),
            url: "/leads/calendar/".to_string(),
            active: path.contains("leads/calendar"),
            indent: true,
            class: String::new(),
        });
    }

    if is_admin || allowed_apps.contains("lean") {
        app_items.push(SidebarItem {
            title: "Lean".to_string(),
            icon: "fas fa-stream".to_string(),
            url: "/lean/".to_string(),
            active: path.contains("/lean"),
            indent: false,
            class: String::new(),
        });
    }

    if is_admin || allowed_apps.contains("ledger") {
        app_items.push(SidebarItem {
            title: "Ledger".to_string(),
            icon: "fas fa-book".to_string(),
            url: "/ledger/".to_string(),
            active: path.contains("/ledger"),
            indent: false,
            class: String::new(),
        });
    }

    if is_admin || allowed_apps.contains("post_media") {
        app_items.push(SidebarItem {
            title: "Post Media".to_string(),
            icon: "fas fa-photo-video".to_string(),
            url: "/post_media/".to_string(),
            active: path.contains("/post_media") && !path.contains("post_media/calendar"),
            indent: false,
            class: String::new(),
        });
        app_items.push(SidebarItem {
            title: "Media Calendar".to_string(),
            icon: "fas fa-calendar-alt".to_string(),
            url: "/post_media/calendar/".to_string(),
            active: path.contains("post_media/calendar"),
            indent: true,
            class: String::new(),
        });
    }

    if is_admin || allowed_apps.contains("kanban") {
        app_items.push(SidebarItem {
            title: "Kanban".to_string(),
            icon: "fas fa-columns".to_string(),
            url: "/kanban/".to_string(),
            active: path.contains("/kanban") && !path.contains("calendar"),
            indent: false,
            class: String::new(),
        });
        app_items.push(SidebarItem {
            title: "Kanban Calendar".to_string(),
            icon: "fas fa-calendar-alt".to_string(),
            url: "/kanban/calendar/".to_string(),
            active: path.contains("/kanban") && path.contains("calendar"),
            indent: true,
            class: String::new(),
        });
    }

    if is_admin || allowed_apps.contains("gantt") {
        app_items.push(SidebarItem {
            title: "Gantt Chart".to_string(),
            icon: "fas fa-stream".to_string(),
            url: "/gantt/".to_string(),
            active: path.starts_with("/gantt"),
            indent: true,
            class: String::new(),
        });
    }

    if is_admin || allowed_apps.contains("mind_map") {
        app_items.push(SidebarItem {
            title: "Mind Map".to_string(),
            icon: "fas fa-project-diagram".to_string(),
            url: "/mind_map/".to_string(),
            active: path.starts_with("/mind_map"),
            indent: false,
            class: String::new(),
        });
    }

    if is_admin || allowed_apps.contains("inventory") {
        app_items.push(SidebarItem {
            title: "Katalog & Harga".to_string(),
            icon: "fas fa-tags".to_string(),
            url: "/inventory/katalog/".to_string(),
            active: path == "/inventory/katalog/" || path == "/inventory/katalog",
            indent: false,
            class: String::new(),
        });
        app_items.push(SidebarItem {
            title: "Produk & Supplier".to_string(),
            icon: "fas fa-boxes".to_string(),
            url: "/inventory/katalog/products/".to_string(),
            active: path.starts_with("/inventory/katalog/products"),
            indent: true,
            class: String::new(),
        });
        app_items.push(SidebarItem {
            title: "Wilayah & Ongkir".to_string(),
            icon: "fas fa-truck".to_string(),
            url: "/inventory/katalog/regions/".to_string(),
            active: path.starts_with("/inventory/katalog/regions"),
            indent: true,
            class: String::new(),
        });
        app_items.push(SidebarItem {
            title: "Generator Katalog PDF".to_string(),
            icon: "fas fa-file-pdf".to_string(),
            url: "/inventory/katalog/generator/".to_string(),
            active: path.starts_with("/inventory/katalog/generator"),
            indent: true,
            class: String::new(),
        });
    }

    if is_admin {
        app_items.push(SidebarItem {
            title: "Agent".to_string(),
            icon: "fas fa-robot".to_string(),
            url: "/agent/briefing/".to_string(),
            active: path.contains("/agent") && !path.contains("/llm"),
            indent: false,
            class: String::new(),
        });
        app_items.push(SidebarItem {
            title: "Test LLM".to_string(),
            icon: "fas fa-vial".to_string(),
            url: "/agent/llm/".to_string(),
            active: path.contains("agent/llm"),
            indent: true,
            class: String::new(),
        });
    }

    groups.push(SidebarGroup {
        section: "Aplikasi".to_string(),
        items: app_items,
    });

    let mut account_items = Vec::new();
    if is_admin {
        account_items.push(SidebarItem {
            title: "Kelola User".to_string(),
            icon: "fas fa-users-cog".to_string(),
            url: "/account/users/".to_string(),
            active: path.starts_with("/account/users"),
            indent: false,
            class: String::new(),
        });
    }
    account_items.push(SidebarItem {
        title: "Ganti Password".to_string(),
        icon: "fas fa-key".to_string(),
        url: "/account/password/".to_string(),
        active: path.starts_with("/account/password"),
        indent: false,
        class: String::new(),
    });
    account_items.push(SidebarItem {
        title: "Logout".to_string(),
        icon: "fas fa-sign-out-alt".to_string(),
        url: "/logout/".to_string(),
        active: false,
        indent: false,
        class: "text-danger".to_string(),
    });

    groups.push(SidebarGroup {
        section: "Akun & Pengaturan".to_string(),
        items: account_items,
    });

    groups
}

pub fn render_page(
    state: &AppState,
    session: &SessionContext,
    template_name: &str,
    mut ctx: Context,
) -> Response {
    session.apply_to_tera(&mut ctx);

    let html = match state.tera.render(template_name, &ctx) {
        Ok(rendered) => rendered,
        Err(err) => {
            tracing::error!("Template render error ({}): {:?}", template_name, err);
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Html(format!(
                    "<h1>Template Render Error</h1><pre>{}</pre>",
                    err
                )),
            )
                .into_response();
        }
    };

    if session.flashes.is_empty() {
        Html(html).into_response()
    } else {
        let mut clean_payload = session.payload.clone();
        clean_payload.flashes.clear();
        let mut headers = HeaderMap::new();
        headers.insert(
            SET_COOKIE,
            build_session_cookie_header(&state.config.secret_key, &clean_payload),
        );
        (headers, Html(html)).into_response()
    }
}

pub fn redirect_with_session(state: &AppState, payload: &SessionPayload, to: &str) -> Response {
    let mut headers = HeaderMap::new();
    headers.insert(
        SET_COOKIE,
        build_session_cookie_header(&state.config.secret_key, payload),
    );
    (headers, Redirect::to(to)).into_response()
}
