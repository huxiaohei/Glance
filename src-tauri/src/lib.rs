pub mod catalog;
pub mod collect;
mod basket;
mod batch;
mod clip;
mod commands;
mod default_app;
pub mod decode;
mod dragout;
pub mod edit;
pub mod fileops;
pub mod library;
pub mod search;
#[cfg(debug_assertions)]
mod lab;
#[cfg(target_os = "macos")]
mod macos_service;
pub mod protocol;
mod shell;
pub mod state;
mod system;
pub mod thumbs;
mod update;

use catalog::registry::Registry;
use catalog::session::Sessions;
use fileops::commands::RecentTargets;
use fileops::undo::UndoLog;
use std::path::Path;
use std::sync::Arc;
use tauri::{Emitter, Manager};
use tauri_plugin_window_state::StateFlags;
use thumbs::{ThumbCache, Thumbs};

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, argv, cwd| {
            match shell::pick_target(&argv, Path::new(&cwd)) {
                Some(path) => shell::submit(app, path),
                None => shell::bring_to_front(app),
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(
            tauri_plugin_window_state::Builder::default()
                .with_state_flags(
                    StateFlags::SIZE | StateFlags::POSITION | StateFlags::MAXIMIZED,
                )
                .build(),
        );
    // 公钥填占位串时插件照常注册：公钥只在校验下载包签名时才解码。
    #[cfg(feature = "updater")]
    let builder = builder.plugin(tauri_plugin_updater::Builder::new().build());
    let undo = UndoLog::default();
    let builder = builder
        .manage(Arc::new(Registry::default()))
        .manage(Arc::new(edit::EditState::default()))
        .manage(update::PendingUpdate::default())
        .manage(Sessions::default())
        .manage(undo.clone())
        .manage(batch::job::BatchState::default())
        .manage(batch::estimate::EstimateState::default())
        .manage(shell::OpenRequests::default())
        .setup(move |app| {
            // 启动参数只记下，不发事件：前端挂载后主动取。
            let argv: Vec<String> = std::env::args().collect();
            let cwd = std::env::current_dir().unwrap_or_default();
            if let Some(path) = shell::pick_target(&argv, &cwd) {
                app.state::<shell::OpenRequests>().put(&path);
            }
            let registry = app.state::<Arc<Registry>>().inner().clone();
            let cache = ThumbCache::new(app.path().app_cache_dir()?.join("thumbs"));
            let cache_dir = cache.dir().to_path_buf();
            // 起不来就跳过，不影响启动。
            let _ = std::thread::Builder::new()
                .name("glance-cache-sweep".into())
                .spawn(move || {
                    thumbs::sweep::sweep(
                        &cache_dir,
                        thumbs::sweep::CACHE_LIMIT,
                        thumbs::sweep::CACHE_TARGET,
                        std::time::SystemTime::now(),
                    );
                });
            app.manage(Thumbs::start(cache, registry.clone()));
            let settings = state::settings::SettingsState::load(&app.path().app_config_dir()?);
            let settings_now = settings.get();
            let theme = settings_now.theme;
            let lang_is_zh = library::lang_is_zh(settings.get().language);
            app.manage(settings);
            // 素材库清单与标注在工作线程里读，不占主线程。
            let config_dir = app.path().app_config_dir()?;
            let emitter = app.handle().clone();
            // session.json 的唯一写入方：素材库工作线程（收集箱计数）也经它写。
            let session_store = Arc::new(state::session::SessionStore::load(&config_dir));
            // 本次启动的时刻：比它早的待登记记录是积压，不记撤销。
            let started_ms = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_millis() as i64);
            // 索引线程：素材库清单由素材库线程交来后才开始建（窗口照常先显示）。
            let search_emitter = app.handle().clone();
            // 当前搜索会话的收件口：索引变了也告诉它（防抖后重算）。
            let search_live = Arc::new(search::session::Live::default());
            let live_for_index = search_live.clone();
            app.manage(search_live);
            app.manage(search::dup::DupState::default());
            let search = search::Handle::start(
                app.path().app_cache_dir()?,
                registry.clone(),
                ThumbCache::new(app.path().app_cache_dir()?.join("thumbs")),
                Box::new(move |ev| {
                    if let search::events::SearchEvent::Changed { roots } = &ev {
                        live_for_index.changed(roots);
                    }
                    let _ = search_emitter.emit(search::events::EVENT, ev);
                }),
            );
            search.set_output_dir(state::settings::batch_dir_name(&settings_now));
            let library_search = search.clone();
            // 智能文件夹清单：先读入（首次写入两个预置），清单变了就交给索引线程发事件与算计数。
            let smart_index = search.clone();
            app.manage(search::smart::SmartStore::spawn(
                config_dir.clone(),
                lang_is_zh,
                Box::new(move |items| smart_index.smart_folders(items.to_vec())),
            ));
            app.state::<Sessions>().set_index(search.clone());
            // 外部图的特征只留在内存里；相似查询的参照图经它取特征。
            let probes = Arc::new(search::probe::ProbeStore::default());
            app.manage(probes.clone());
            app.manage(Arc::new(search::probe::SimilarResolver {
                registry: registry.clone(),
                index: search.clone(),
                probes,
                decoder: decode::Decoder::SYSTEM,
            }));
            app.manage(search);
            let library = library::Handle::start(
                config_dir.clone(),
                app.path().home_dir()?,
                vec![config_dir.clone(), app.path().app_cache_dir()?],
                registry,
                lang_is_zh,
                Box::new(move |ev| {
                    let _ = emitter.emit("library", ev);
                }),
                undo,
                session_store.clone(),
                started_ms,
                Some(library_search),
            );
            // 浏览器本机通道的登记：后台线程里检查、缺了就补，失败静默。
            if let (Ok(home), Ok(exe)) = (app.path().home_dir(), std::env::current_exe()) {
                let env = collect::register::RegEnv {
                    home,
                    config_dir: config_dir.clone(),
                    exe,
                };
                let _ = std::thread::Builder::new()
                    .name("glance-collector-reg".into())
                    .spawn(move || collect::register::ensure(&env));
            }
            // 收件进程写下的待登记记录：启动时扫一遍，之后监听。起不来时由工作线程的定时检查兜底。
            if let Some(consumer) = collect::consume::start(config_dir, library.clone(), started_ms)
            {
                app.manage(consumer);
            }
            app.manage(library);
            app.manage(RecentTargets::new(session_store.clone()));
            app.manage(session_store);
            app.manage(state::recents::RecentsState::load(
                &app.path().app_config_dir()?,
            ));
            state::settings::apply_window_theme(app.handle(), theme);
            #[cfg(target_os = "macos")]
            macos_service::install(app.handle());
            Ok(())
        })
        .register_asynchronous_uri_scheme_protocol("glance", |ctx, request, responder| {
            let app = ctx.app_handle().clone();
            let path = request.uri().path().to_owned();
            // 读文件不得占用主线程。
            tauri::async_runtime::spawn_blocking(move || {
                let registry = app.state::<Arc<Registry>>();
                let thumbs = app.state::<Arc<Thumbs>>();
                let edit = app.state::<Arc<edit::EditState>>();
                let ctx = protocol::Ctx::new(&registry, thumbs.cache(), &edit);
                responder.respond(protocol::respond(&ctx, &path));
            });
        });

    #[cfg(debug_assertions)]
    let builder = builder.invoke_handler(tauri::generate_handler![
        commands::open_path,
        default_app::default_app_status,
        default_app::default_app_set,
        commands::thumbs_subscribe,
        commands::thumbs_want,
        commands::image_details,
        commands::basket_check,
        commands::image_status,
        basket::basket_save,
        basket::basket_restore,
        basket::browse_dir,
        batch::plan::batch_plan,
        batch::job::batch_start,
        batch::job::batch_cancel,
        batch::estimate::batch_estimate,
        batch::estimate::batch_estimate_cancel,
        commands::recents_list,
        commands::recents_pin,
        commands::recents_remove,
        commands::recents_note,
        shell::take_open_request,
        update::update_check,
        update::update_install,
        fileops::commands::fs_trash,
        fileops::commands::fs_rename,
        fileops::commands::fs_mkdir,
        fileops::commands::fs_rename_dir,
        fileops::commands::fs_trash_dir,
        fileops::commands::fs_open_subdir,
        fileops::commands::fs_move,
        fileops::commands::fs_copy,
        fileops::commands::fs_undo,
        fileops::commands::fs_undo_token,
        fileops::commands::fs_recent_targets,
        fileops::paste::paste,
        fileops::paste::paste_open,
        system::clipboard_copy_image,
        system::clipboard_copy_paths,
        system::clipboard_copy_coords,
        system::clipboard_copy_ai_prompt,
        system::open_in_maps,
        system::reveal,
        system::open_codec_help,
        dragout::drag_out,
        edit::commands::edit_open,
        edit::commands::edit_preview,
        edit::commands::edit_pick,
        edit::commands::edit_close,
        edit::commands::edit_save,
        edit::commands::edit_params_get,
        edit::commands::edit_params_set,
        library::commands::library_list,
        library::commands::library_add,
        library::commands::library_remove,
        library::commands::library_set_default,
        library::commands::library_inbox,
        library::commands::library_set_inbox,
        library::commands::annot_get,
        library::commands::annot_tags,
        library::commands::annot_rating,
        library::commands::annot_note,
        library::commands::tags_list,
        search::commands::search_query,
        search::commands::search_open,
        search::commands::search_update,
        search::commands::search_dup,
        search::commands::search_dup_cancel,
        search::commands::search_clock,
        search::commands::search_features,
        search::commands::search_facets,
        search::commands::search_pick,
        search::commands::search_probe_path,
        search::commands::search_probe_clipboard,
        search::commands::index_status,
        search::commands::index_rebuild,
        search::commands::smart_counts,
        search::commands::smart_list,
        search::commands::smart_save,
        search::commands::smart_update,
        search::commands::smart_rename,
        search::commands::smart_delete,
        library::commands::tag_rename,
        library::commands::tag_delete,
        library::commands::library_poke,
        library::commands::annot_open_source,
        collect::commands::inbox_unread,
        collect::commands::inbox_seen,
        collect::commands::library_open_inbox,
        collect::commands::collector_status,
        collect::commands::collector_repair,
        collect::commands::collector_open_store,
        state::settings::settings_get,
        state::settings::settings_set,
        lab::lab_register_dir,
        lab::lab_protocol_hits,
        lab::lab_trash,
        lab::lab_restore,
        lab::lab_heic_probe
    ]);

    #[cfg(not(debug_assertions))]
    let builder = builder.invoke_handler(tauri::generate_handler![
        commands::open_path,
        default_app::default_app_status,
        default_app::default_app_set,
        commands::thumbs_subscribe,
        commands::thumbs_want,
        commands::image_details,
        commands::basket_check,
        commands::image_status,
        basket::basket_save,
        basket::basket_restore,
        basket::browse_dir,
        batch::plan::batch_plan,
        batch::job::batch_start,
        batch::job::batch_cancel,
        batch::estimate::batch_estimate,
        batch::estimate::batch_estimate_cancel,
        commands::recents_list,
        commands::recents_pin,
        commands::recents_remove,
        commands::recents_note,
        shell::take_open_request,
        update::update_check,
        update::update_install,
        fileops::commands::fs_trash,
        fileops::commands::fs_rename,
        fileops::commands::fs_mkdir,
        fileops::commands::fs_rename_dir,
        fileops::commands::fs_trash_dir,
        fileops::commands::fs_open_subdir,
        fileops::commands::fs_move,
        fileops::commands::fs_copy,
        fileops::commands::fs_undo,
        fileops::commands::fs_undo_token,
        fileops::commands::fs_recent_targets,
        fileops::paste::paste,
        fileops::paste::paste_open,
        system::clipboard_copy_image,
        system::clipboard_copy_paths,
        system::clipboard_copy_coords,
        system::clipboard_copy_ai_prompt,
        system::open_in_maps,
        system::reveal,
        system::open_codec_help,
        dragout::drag_out,
        edit::commands::edit_open,
        edit::commands::edit_preview,
        edit::commands::edit_pick,
        edit::commands::edit_close,
        edit::commands::edit_save,
        edit::commands::edit_params_get,
        edit::commands::edit_params_set,
        library::commands::library_list,
        library::commands::library_add,
        library::commands::library_remove,
        library::commands::library_set_default,
        library::commands::library_inbox,
        library::commands::library_set_inbox,
        library::commands::annot_get,
        library::commands::annot_tags,
        library::commands::annot_rating,
        library::commands::annot_note,
        library::commands::tags_list,
        search::commands::search_query,
        search::commands::search_open,
        search::commands::search_update,
        search::commands::search_dup,
        search::commands::search_dup_cancel,
        search::commands::search_clock,
        search::commands::search_features,
        search::commands::search_facets,
        search::commands::search_pick,
        search::commands::search_probe_path,
        search::commands::search_probe_clipboard,
        search::commands::index_status,
        search::commands::index_rebuild,
        search::commands::smart_counts,
        search::commands::smart_list,
        search::commands::smart_save,
        search::commands::smart_update,
        search::commands::smart_rename,
        search::commands::smart_delete,
        library::commands::tag_rename,
        library::commands::tag_delete,
        library::commands::library_poke,
        library::commands::annot_open_source,
        collect::commands::inbox_unread,
        collect::commands::inbox_seen,
        collect::commands::library_open_inbox,
        collect::commands::collector_status,
        collect::commands::collector_repair,
        collect::commands::collector_open_store,
        state::settings::settings_get,
        state::settings::settings_set
    ]);

    builder
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|_app, _event| {
            if let tauri::RunEvent::Exit = _event {
                if let Some(library) = _app.try_state::<library::Handle>() {
                    // 未写出的标注改动立刻写出，最多等 2 秒。
                    library.flush(std::time::Duration::from_secs(2));
                }
                if let Some(search) = _app.try_state::<search::Handle>() {
                    // 索引尽力写一次，最多等 1 秒。
                    search.flush(std::time::Duration::from_secs(1));
                }
            }
            #[cfg(target_os = "macos")]
            {
                let target = match _event {
                    tauri::RunEvent::Opened { urls } => shell::url_target(&urls),
                    _ => None,
                };
                if let Some(path) = target {
                    shell::submit(_app, path);
                }
            }
        });
}
