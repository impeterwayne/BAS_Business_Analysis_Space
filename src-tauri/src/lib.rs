pub mod app_discovery;
pub mod commands;
pub mod domain;
pub mod platform;
pub mod runtimes;
pub mod services;
pub mod state;

use std::path::PathBuf;
use std::sync::Arc;
use tauri::{Emitter, Manager, RunEvent, WebviewUrl, WebviewWindowBuilder};

use crate::domain::update::current_node_platform;
use crate::platform::{fix_unix_path, open_external_url, simplify_windows_path};
use crate::runtimes::AppPaths;
use crate::services::device::DeviceService;
use crate::services::device_stream::DeviceStreamService;
use crate::services::syncthing::SyncthingService;
use crate::services::update::UpdateService;
use crate::services::workspace_service::WorkspaceService;
use crate::services::workspace_store::WorkspaceConfigStore;
use crate::state::AppState;

fn detect_dev_repo_dir() -> Option<PathBuf> {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let parent = manifest_dir.parent()?;
    if parent.join("toolkits").exists() {
        Some(parent.to_path_buf())
    } else {
        None
    }
}

#[cfg(target_os = "macos")]
fn install_mac_app_menu(app: &tauri::App) -> tauri::Result<()> {
    use tauri::menu::{MenuBuilder, PredefinedMenuItem, SubmenuBuilder};

    let app_menu = SubmenuBuilder::new(app, "BA Space")
        .about(None)
        .separator()
        .services()
        .separator()
        .hide()
        .hide_others()
        .show_all()
        .separator()
        .quit()
        .build()?;

    let edit_menu = SubmenuBuilder::new(app, "Edit")
        .undo()
        .redo()
        .separator()
        .cut()
        .copy()
        .paste()
        .select_all()
        .build()?;

    let view_menu = SubmenuBuilder::new(app, "View")
        .fullscreen()
        .build()?;

    // Intentionally omits Close (Cmd+W) so Cmd+W doesn't close the single window and quit the app.
    let window_menu = SubmenuBuilder::new(app, "Window")
        .minimize()
        .item(&PredefinedMenuItem::separator(app)?)
        .build()?;

    let menu = MenuBuilder::new(app)
        .items(&[&app_menu, &edit_menu, &view_menu, &window_menu])
        .build()?;
    app.set_menu(menu)?;
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    fix_unix_path();

    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            let resource_dir = simplify_windows_path(
                app.path()
                    .resource_dir()
                    .unwrap_or_else(|_| std::env::current_dir().unwrap_or_default()),
            );
            let user_data_dir = simplify_windows_path(
                app.path()
                    .app_data_dir()
                    .unwrap_or_else(|_| crate::platform::roaming_config_dir().join("ba-space")),
            );
            let dev_repo_dir = if cfg!(debug_assertions) {
                detect_dev_repo_dir()
            } else {
                None
            };
            let is_packaged = !cfg!(debug_assertions);

            let paths = Arc::new(AppPaths {
                resource_dir,
                dev_repo_dir,
                user_data_dir: user_data_dir.clone(),
                is_packaged,
            });

            let config_path = user_data_dir.join("workspaces.json");
            let workspace_store = Arc::new(WorkspaceConfigStore::new(config_path));
            workspace_store.load_config();

            let workspace_service = Arc::new(WorkspaceService::new(workspace_store.clone()));
            let device_service = Arc::new(DeviceService::new(paths.clone(), workspace_service.clone()));
            let device_stream_service = Arc::new(DeviceStreamService::new(device_service.clone()));
            let syncthing_service = Arc::new(SyncthingService::new(workspace_service.clone()));
            let update_service = Arc::new(UpdateService::new(
                app.package_info().version.to_string(),
                user_data_dir.join("updates"),
            ));

            // Wire cross-service hooks
            {
                let st = syncthing_service.clone();
                workspace_service.set_on_project_changed(Arc::new(move |project_path| {
                    st.on_local_project_changed(project_path);
                }));
            }
            {
                let handle = app.handle().clone();
                syncthing_service.set_on_state_updated(Arc::new(move |payload| {
                    let _ = handle.emit("syncthing:updated", payload);
                }));
            }
            {
                let handle = app.handle().clone();
                update_service.set_on_state_changed(Arc::new(move |state| {
                    let _ = handle.emit("update:state-changed", state);
                }));
            }

            // Initial manifest import & Syncthing event loop
            syncthing_service.import_all_synced_projects();
            syncthing_service.start();

            let http = reqwest::Client::builder()
                .redirect(reqwest::redirect::Policy::limited(10))
                .build()
                .unwrap_or_else(|_| reqwest::Client::new());

            app.manage(AppState {
                paths,
                http,
                workspace_store,
                workspace_service,
                device_service,
                device_stream_service,
                syncthing_service,
                update_service,
            });

            #[cfg(target_os = "macos")]
            let _ = install_mac_app_menu(app);

            let platform_js = format!(
                "window.__BAS_PLATFORM__ = {:?};",
                current_node_platform()
            );

            #[allow(unused_mut)]
            let mut win_builder = WebviewWindowBuilder::new(
                app,
                "main",
                WebviewUrl::App("index.html".into()),
            )
            .title("BA Space")
            .inner_size(1400.0, 920.0)
            .min_inner_size(900.0, 600.0)
            .decorations(cfg!(target_os = "macos"))
            .background_color(tauri::window::Color(8, 8, 13, 255))
            .initialization_script(&platform_js)
            .on_navigation(|url| {
                let scheme = url.scheme();
                let host = url.host_str().unwrap_or("");
                // Allow internal Tauri app URLs and localhost dev/stream URLs
                if scheme == "tauri" || host == "tauri.localhost" || host == "127.0.0.1" || host == "localhost" {
                    return true;
                }
                if scheme == "http" || scheme == "https" {
                    let _ = open_external_url(url.as_str(), false);
                    return false;
                }
                false
            });

            #[cfg(target_os = "macos")]
            {
                win_builder = win_builder
                    .title_bar_style(tauri::TitleBarStyle::Overlay)
                    .hidden_title(true);
            }

            win_builder.build()?;

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            // Workspace & Settings
            commands::workspace::get_workspaces,
            commands::workspace::settings_get,
            commands::workspace::settings_update,
            commands::workspace::select_executable,
            commands::workspace::select_directory,
            commands::workspace::add_project,
            commands::workspace::remove_project,
            commands::workspace::dir_create,
            commands::workspace::path_exists,
            commands::workspace::select_apk_file,
            commands::workspace::get_file_info,
            // Symlinks
            commands::workspace::symlink_check_status,
            commands::workspace::symlink_create,
            commands::workspace::symlink_delete,
            commands::workspace::symlink_scan,
            // Toolkits
            commands::workspace::toolkit_get_default_sources,
            commands::workspace::toolkit_check_status,
            commands::workspace::toolkit_deploy,
            commands::workspace::toolkit_remove,
            // Project metadata, competitors & ADB shortcuts
            commands::workspace::project_update_metadata,
            commands::workspace::project_add_apk,
            commands::workspace::project_remove_apk,
            commands::workspace::project_add_competitor,
            commands::workspace::project_update_competitor,
            commands::workspace::project_remove_competitor,
            commands::workspace::project_link_competitor_apk,
            commands::workspace::project_unlink_competitor_apk,
            commands::workspace::project_sync_ba_config,
            commands::workspace::competitor_detect_app,
            commands::workspace::competitor_fetch_icon,
            commands::workspace::adb_install_apk,
            commands::workspace::adb_launch_app,
            // Launchers & integration detection
            commands::launchers::detect_integration_paths,
            commands::launchers::open_external,
            commands::launchers::open_in_explorer,
            commands::launchers::open_in_vscode,
            commands::launchers::open_in_android_studio,
            commands::launchers::open_in_antigravity,
            commands::launchers::open_in_antigravity_agent,
            commands::launchers::open_in_claude_desktop,
            commands::launchers::open_in_figma,
            commands::launchers::open_in_obsidian,
            commands::launchers::scrcpy_mirror,
            commands::launchers::scrcpy_capture_ui,
            commands::launchers::scrcpy_device_list,
            // BAKit & Mobilerun Setup
            commands::bakit::bakit_mcp_status,
            commands::bakit::bakit_mcp_register,
            commands::bakit::bakit_mcp_unregister,
            commands::bakit::bakit_mcp_unregister_global,
            commands::bakit::mobilerun_setup_status,
            commands::bakit::mobilerun_setup_install,
            commands::bakit::bakit_figma_mcp_status,
            commands::bakit::bakit_figma_mcp_register,
            commands::bakit::bakit_figma_mcp_unregister,
            commands::bakit::bakit_agents_md_status,
            commands::bakit::bakit_agents_md_apply,
            commands::bakit::bakit_agents_md_remove,
            // ReaKit / JADX
            commands::reakit::competitor_download_apk,
            commands::reakit::competitor_decompile_jadx,
            commands::reakit::competitor_open_jadx_source,
            commands::reakit::competitor_get_reakit_status,
            // Device Manager & Live Stream
            commands::device::device_list,
            commands::device::device_get_active,
            commands::device::device_set_active,
            commands::device::device_connect_wireless,
            commands::device::device_disconnect_wireless,
            commands::device::device_enable_tcpip,
            commands::device::device_reboot,
            commands::device::device_restart_server,
            commands::device::device_mirror,
            commands::device::device_capture_ui,
            commands::device::device_install_apk,
            commands::device::device_launch_app,
            commands::device::device_send_key,
            commands::device::device_setup_mobilerun,
            commands::device::device_stream_start,
            commands::device::device_stream_stop,
            commands::device::device_stream_status,
            commands::device::device_stream_touch,
            commands::device::device_stream_key,
            commands::device::device_stream_text,
            commands::device::device_stream_scroll,
            commands::device::device_stream_action,
            // Syncthing
            commands::syncthing::syncthing_get_state,
            commands::syncthing::syncthing_configure_root,
            commands::syncthing::syncthing_toggle_project,
            commands::syncthing::syncthing_rescan,
            commands::syncthing::syncthing_start_daemon,
            commands::syncthing::syncthing_open_web_ui,
            commands::syncthing::syncthing_resolve_conflict,
            commands::syncthing::syncthing_import_discovered_project,
            // Updater
            commands::update::update_get_state,
            commands::update::update_check,
            commands::update::update_download,
            commands::update::update_cancel_download,
            commands::update::update_install,
            commands::update::update_reveal_file,
            commands::update::update_open_release_page,
        ])
        .build(tauri::generate_context!())
        .expect("error while building BA Space Tauri application");

    app.run(|app_handle, event| {
        if let RunEvent::Exit = event {
            if let Some(state) = app_handle.try_state::<AppState>() {
                state.update_service.cancel_download();
                state.syncthing_service.stop();
                state.device_stream_service.stop_all_streams();
            }
        }
    });
}
