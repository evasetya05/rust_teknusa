pub mod account;
pub mod agent;
pub mod auth;
pub mod dashboard;
pub mod entity;
pub mod gantt;
pub mod inventory;
pub mod kanban;
pub mod leads;
pub mod lean;
pub mod ledger;
pub mod mind_map;
pub mod post_media;

use axum::routing::{get, post};
use axum::Router;

use crate::state::AppState;

pub fn build_router() -> Router<AppState> {
    Router::new()
        // Root & Auth
        .route("/", get(auth::root_redirect))
        .route("/login/", get(auth::login_get).post(auth::login_post))
        .route("/register/", get(auth::register_get).post(auth::register_post))
        .route("/logout/", get(auth::logout_handler).post(auth::logout_handler))
        .route("/account/result.html", get(auth::account_result))
        // Account & User Management
        .route("/account/users/", get(account::user_list))
        .route(
            "/account/users/create/",
            get(account::user_create_get).post(account::user_create_post),
        )
        .route(
            "/account/users/:pk/edit/",
            get(account::user_edit_get).post(account::user_edit_post),
        )
        .route(
            "/account/password/",
            get(account::change_password_get).post(account::change_password_post),
        )
        // Dashboard
        .route("/dashboard/", get(dashboard::dashboard_view))
        // Entity
        .route("/entity/", get(entity::entity_list))
        .route(
            "/entity/create/",
            get(entity::entity_create_get).post(entity::entity_create_post),
        )
        .route(
            "/entity/:pk/edit/",
            get(entity::entity_edit_get).post(entity::entity_edit_post),
        )
        .route(
            "/entity/:pk/delete/",
            get(entity::entity_delete_get).post(entity::entity_delete_post),
        )
        .route("/entity/select/", post(entity::select_entity))
        // Leads
        .route("/leads/", get(leads::lead_list))
        .route("/leads/batches/", get(leads::batch_list))
        .route(
            "/leads/batches/create/",
            get(leads::batch_create_get).post(leads::batch_create_post),
        )
        .route(
            "/leads/batches/:pk/edit/",
            get(leads::batch_edit_get).post(leads::batch_edit_post),
        )
        .route("/leads/batches/:pk/delete/", post(leads::batch_delete_post))
        .route("/leads/lead/:pk/", get(leads::lead_detail_get).post(leads::lead_detail_post))
        .route("/leads/lead/:pk/batch/", post(leads::lead_assign_batch_post))
        .route(
            "/leads/lead/:pk/follow-up/toggle/",
            post(leads::lead_follow_up_toggle_post),
        )
        .route("/leads/create/", get(leads::lead_create_get).post(leads::lead_create_post))
        .route(
            "/leads/lead/:pk/edit/",
            get(leads::lead_edit_get).post(leads::lead_edit_post),
        )
        .route("/leads/analysis/", get(leads::lead_analysis))
        .route("/leads/graphic/", get(leads::lead_graphic))
        .route("/leads/calendar/", get(leads::lead_calendar))
        .route("/leads/calendar/events/", get(leads::lead_calendar_events))
        // Lean
        .route("/lean/", get(lean::idea_list))
        .route("/lean/ideas/create/", get(lean::idea_create_get).post(lean::idea_create_post))
        .route("/lean/idea/:pk/", get(lean::idea_detail))
        .route("/lean/idea/:pk/edit/", get(lean::idea_edit_get).post(lean::idea_edit_post))
        .route("/lean/idea/:pk/build/add/", post(lean::build_add_post))
        .route("/lean/build/:pk/edit/", get(lean::build_edit_get).post(lean::build_edit_post))
        .route("/lean/build/:pk/product/add/", post(lean::product_add_post))
        .route("/lean/product/:pk/edit/", get(lean::product_edit_get).post(lean::product_edit_post))
        .route("/lean/product/:pk/measure/add/", post(lean::measure_add_post))
        .route("/lean/measure/:pk/edit/", get(lean::measure_edit_get).post(lean::measure_edit_post))
        .route("/lean/measure/:pk/datapoint/add/", post(lean::datapoint_add_post))
        .route(
            "/lean/datapoint/:pk/edit/",
            get(lean::datapoint_edit_get).post(lean::datapoint_edit_post),
        )
        .route("/lean/idea/:pk/learning/add/", post(lean::learning_add_post))
        .route(
            "/lean/learning/:pk/edit/",
            get(lean::learning_edit_get).post(lean::learning_edit_post),
        )
        // Ledger
        .route("/ledger/", get(ledger::ledger_index))
        .route("/ledger/accounts/accounts/", get(ledger::account_list))
        .route(
            "/ledger/accounts/accounts/new/",
            get(ledger::account_create_get).post(ledger::account_create_post),
        )
        .route(
            "/ledger/journal/journal/create/",
            get(ledger::create_journal_entry_get).post(ledger::create_journal_entry_post),
        )
        .route("/ledger/journal/journal/list/", get(ledger::journal_list))
        .route(
            "/ledger/journal/journal/edit/:pk/",
            get(ledger::journal_edit_get).post(ledger::journal_edit_post),
        )
        .route("/ledger/closing/closing-periods/", get(ledger::closing_period_list))
        .route(
            "/ledger/closing/closing-periods/:period/close/",
            get(ledger::close_period).post(ledger::close_period),
        )
        .route("/ledger/report/report/", get(ledger::ledger_report))
        .route(
            "/ledger/report/report/profit-loss/",
            get(ledger::profit_and_loss_report),
        )
        .route(
            "/ledger/accounts/ledger/report/balance-sheet/",
            get(ledger::balance_sheet_view),
        )
        .route("/ledger/profitabilitas/profitabilitas/", get(ledger::profitabilitas_view))
        .route("/ledger/solvabilitas/solvabilitas/", get(ledger::solvabilitas_view))
        .route("/ledger/ratio/transactions/", get(ledger::ratio_transactions_api))
        .route("/ledger/report/dimension-analysis/", get(ledger::dimension_report))
        .route(
            "/ledger/report/report/dimension-analysis/",
            get(ledger::dimension_report),
        )
        .route("/ledger/dimensions/", get(ledger::dimensions_manage_get))
        .route("/ledger/dimensions/create/", post(ledger::dimensions_create_post))
        // Post Media
        .route("/post_media/", get(post_media::channel_list))
        .route("/post_media/calendar/", get(post_media::post_media_calendar))
        .route(
            "/post_media/calendar/events/",
            get(post_media::post_media_calendar_events),
        )
        .route("/post_media/post_media_home/", get(post_media::post_media_home))
        .route("/post_media/channel/:pk/", get(post_media::channel_detail))
        .route(
            "/post_media/add/",
            get(post_media::channel_add_get).post(post_media::channel_add_post),
        )
        .route(
            "/post_media/edit/:pk/",
            get(post_media::channel_edit_get).post(post_media::channel_edit_post),
        )
        .route("/post_media/analytics/", get(post_media::channel_analytics))
        .route(
            "/post_media/analytics/export/",
            get(post_media::export_channel_analytics),
        )
        .route(
            "/post_media/channel/:pk/update-performance/",
            get(post_media::update_performance_get).post(post_media::update_performance_post),
        )
        .route("/post_media/ide-konten/", get(post_media::ide_konten_list))
        .route("/post_media/ide-konten/generate/", post(post_media::ide_konten_generate))
        // Kanban
        .route("/kanban/", get(kanban::board_list))
        .route("/kanban/calendar/", get(kanban::kanban_calendar))
        .route("/kanban/board/:pk/", get(kanban::board_detail))
        .route(
            "/kanban/board/:pk/edit/",
            get(kanban::board_edit_get).post(kanban::board_edit_post),
        )
        .route("/kanban/board/:pk/calendar/", get(kanban::board_calendar))
        .route(
            "/kanban/board/add/",
            get(kanban::board_add_get).post(kanban::board_add_post),
        )
        .route(
            "/kanban/task/add/",
            get(kanban::task_add_get).post(kanban::task_add_post),
        )
        .route(
            "/kanban/task/:pk/edit/",
            get(kanban::task_edit_get).post(kanban::task_edit_post),
        )
        .route("/kanban/task/:pk/delete/", post(kanban::task_delete_post))
        .route("/kanban/task/move/", post(kanban::task_move_post))
        .route(
            "/kanban/task/:task_id/comment/add/",
            get(kanban::task_comment_add_get).post(kanban::task_comment_add_post),
        )
        .route(
            "/kanban/comment/:pk/delete/",
            post(kanban::task_comment_delete_post),
        )
        .route(
            "/kanban/task/:task_id/attachment/add/",
            get(kanban::task_attachment_add_get).post(kanban::task_attachment_add_post),
        )
        .route(
            "/kanban/attachment/:pk/delete/",
            post(kanban::task_attachment_delete_post),
        )
        .route(
            "/kanban/task/:task_id/checklist/add/",
            post(kanban::task_checklist_add_post),
        )
        .route(
            "/kanban/checklist/:pk/toggle/",
            post(kanban::task_checklist_toggle_post),
        )
        .route(
            "/kanban/checklist/:pk/delete/",
            post(kanban::task_checklist_delete_post),
        )
        // Gantt
        .route("/gantt/", get(gantt::gantt_view))
        .route("/gantt/task/:task_id/dates/", post(gantt::update_task_dates))
        .route("/gantt/dependency/add/", post(gantt::dependency_add))
        .route("/gantt/dependency/:pk/delete/", post(gantt::dependency_delete))
        .route("/gantt/milestone/add/", post(gantt::milestone_add))
        .route("/gantt/milestone/:pk/toggle/", post(gantt::milestone_toggle))
        .route("/gantt/milestone/:pk/move/", post(gantt::milestone_move))
        .route("/gantt/milestone/:pk/delete/", post(gantt::milestone_delete))
        .route("/gantt/baseline/set/", post(gantt::baseline_set))
        .route("/gantt/baseline/clear/", post(gantt::baseline_clear))
        // Mind Map
        .route("/mind_map/", get(mind_map::project_list))
        .route(
            "/mind_map/project/create/",
            get(mind_map::project_create_get).post(mind_map::project_create_post),
        )
        .route("/mind_map/project/:pk/", get(mind_map::project_detail))
        .route(
            "/mind_map/project/:pk/edit/",
            get(mind_map::project_edit_get).post(mind_map::project_edit_post),
        )
        .route(
            "/mind_map/project/:pk/delete/",
            post(mind_map::project_delete_post),
        )
        .route(
            "/mind_map/project/:pk/node/create/",
            post(mind_map::node_create_post),
        )
        .route(
            "/mind_map/project/:pk/node/quick-create/",
            post(mind_map::node_quick_create_post),
        )
        .route("/mind_map/node/:node_id/edit/", post(mind_map::node_edit_post))
        .route(
            "/mind_map/node/:node_id/rename/",
            post(mind_map::node_rename_post),
        )
        .route("/mind_map/node/:node_id/move/", post(mind_map::node_move_post))
        .route(
            "/mind_map/node/:node_id/delete/",
            post(mind_map::node_delete_post),
        )
        .route(
            "/mind_map/project/:pk/edge/create/",
            post(mind_map::edge_create_post),
        )
        .route("/mind_map/edge/:edge_id/edit/", post(mind_map::edge_edit_post))
        .route(
            "/mind_map/edge/:edge_id/delete/",
            post(mind_map::edge_delete_post),
        )
        // Inventory & Katalog Harga (Internal Admin)
        .route("/inventory/katalog/", get(inventory::katalog::pricing_dashboard))
        .route(
            "/inventory/katalog/pricing/save/",
            post(inventory::katalog::pricing_rule_save_post),
        )
        .route(
            "/inventory/katalog/products/",
            get(inventory::katalog::products_list),
        )
        .route(
            "/inventory/katalog/products/create/",
            post(inventory::katalog::product_create_post),
        )
        .route(
            "/inventory/katalog/products/:pk/edit/",
            post(inventory::katalog::product_edit_post),
        )
        .route(
            "/inventory/katalog/products/:pk/delete/",
            post(inventory::katalog::product_delete_post),
        )
        .route(
            "/inventory/katalog/suppliers/create/",
            post(inventory::katalog::supplier_create_post),
        )
        .route(
            "/inventory/katalog/suppliers/:supplier_id/link-product/",
            post(inventory::katalog::supplier_link_product_post),
        )
        .route(
            "/inventory/katalog/products/:pk/supplier-price/add/",
            post(inventory::katalog::supplier_price_add_post),
        )
        .route(
            "/inventory/katalog/supplier-price/:price_id/edit/",
            post(inventory::katalog::supplier_price_edit_post),
        )
        .route(
            "/inventory/katalog/supplier-price/:price_id/activate/",
            post(inventory::katalog::supplier_price_activate_post),
        )
        .route(
            "/inventory/katalog/supplier-price/:price_id/delete/",
            post(inventory::katalog::supplier_price_delete_post),
        )
        .route(
            "/inventory/katalog/regions/",
            get(inventory::katalog::regions_list),
        )
        .route(
            "/inventory/katalog/regions/create/",
            post(inventory::katalog::region_create_post),
        )
        .route(
            "/inventory/katalog/regions/:pk/edit/",
            post(inventory::katalog::region_edit_post),
        )
        .route(
            "/inventory/katalog/regions/:pk/delete/",
            post(inventory::katalog::region_delete_post),
        )
        .route(
            "/inventory/katalog/generator/",
            get(inventory::katalog::generator_page),
        )
        .route(
            "/inventory/katalog/generator/save/",
            post(inventory::katalog::publication_save_post),
        )
        .route(
            "/inventory/katalog/generator/:pk/toggle-public/",
            post(inventory::katalog::publication_toggle_public_post),
        )
        .route(
            "/inventory/katalog/generator/:pk/delete/",
            post(inventory::katalog::publication_delete_post),
        )
        // Katalog Publik & Download PDF (Terbuka untuk Umum Tanpa Login jika is_public=TRUE)
        .route("/katalog/:slug/", get(inventory::katalog::public_catalog_view))
        .route("/katalog/:slug/pdf/", get(inventory::katalog::public_catalog_pdf))
        // Agent AI & LLM
        .route("/agent/briefing/", get(agent::briefing_view))
        .route("/agent/llm/", get(agent::llm_status_view))
        .route("/agent/llm/settings/", post(agent::llm_settings_view))
        .route("/agent/llm/test/", post(agent::llm_test_view))
        .route("/agent/llm/test-suite/", post(agent::llm_test_suite_view))
        .route("/agent/chat/", post(agent::chat_view))
}

