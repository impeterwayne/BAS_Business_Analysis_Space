import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { getCurrentWindow } from '@tauri-apps/api/window';

function detectPlatform(): string {
  const injected = (window as any).__BAS_PLATFORM__;
  if (typeof injected === 'string' && injected) return injected;
  const ua = (navigator.userAgent || '').toLowerCase();
  const plat = (navigator.platform || '').toLowerCase();
  if (plat.includes('mac') || ua.includes('mac os')) return 'darwin';
  if (plat.includes('win') || ua.includes('windows')) return 'win32';
  return 'linux';
}

function subscribeEvent<T>(eventName: string, callback: (payload: T) => void): () => void {
  let active = true;
  let unlisten: UnlistenFn | null = null;

  listen<T>(eventName, (event) => {
    if (active) callback(event.payload);
  })
    .then((fn) => {
      if (active) {
        unlisten = fn;
      } else {
        fn();
      }
    })
    .catch((err) => {
      console.error(`[tauriBridge] Failed to listen to "${eventName}":`, err);
    });

  return () => {
    active = false;
    if (unlisten) {
      unlisten();
      unlisten = null;
    }
  };
}

function installTauriTitlebarAndLinkHandlers(): void {
  const bind = () => {
    const titlebar = document.getElementById('titlebar');
    if (titlebar) {
      titlebar.addEventListener('mousedown', (e: MouseEvent) => {
        if (e.button !== 0) return;
        const target = e.target as HTMLElement | null;
        if (target?.closest('button, a, input, select, textarea, .titlebar-btn, .titlebar-update-pill, .titlebar-crumb-pill')) {
          return;
        }
        if (e.detail === 2) {
          void getCurrentWindow().toggleMaximize();
        } else {
          void getCurrentWindow().startDragging();
        }
      });
    }

    // Match Electron's setWindowOpenHandler + will-navigate behavior for external HTTP(S) links.
    document.addEventListener('click', (e: MouseEvent) => {
      const target = (e.target as HTMLElement | null)?.closest('a[href]') as HTMLAnchorElement | null;
      if (!target) return;
      const href = target.getAttribute('href') || '';
      if (/^https?:\/\//i.test(href)) {
        e.preventDefault();
        void (window as any).api?.openExternal(href);
      }
    });
  };

  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', bind, { once: true });
  } else {
    bind();
  }
}

export function installTauriBridgeIfNeeded(): void {
  if ((window as any).api) return;
  if (!('__TAURI_INTERNALS__' in window)) return;

  const win = getCurrentWindow();

  (window as any).api = {
    platform: detectPlatform(),

    // ── Window controls ──
    minimize: () => {
      void win.minimize();
    },
    maximize: () => {
      void win.toggleMaximize();
    },
    close: () => {
      void win.close();
    },

    // ── Workspace management ──
    getWorkspaces: () => invoke('get_workspaces'),
    getSettings: () => invoke('settings_get'),
    updateSettings: (settings: any) => invoke('settings_update', { settings }),
    selectExecutable: () => invoke('select_executable'),
    detectIntegrationPaths: () => invoke('detect_integration_paths'),
    addProject: () => invoke('add_project'),
    removeProject: (path: string) => invoke('remove_project', { path }),

    // ── Launch actions ──
    openInExplorer: (path: string) => invoke('open_in_explorer', { path }),
    openExternal: (url: string) => invoke('open_external', { url }),
    openInAndroidStudio: (path: string) => invoke('open_in_android_studio', { path }),
    openInVsCode: (path: string) => invoke('open_in_vscode', { path }),
    openInEditor: (path: string) => invoke('open_in_vscode', { path }),
    openInAntigravity: (path: string) => invoke('open_in_antigravity', { path }),
    openInAntigravityAgent: (path: string) => invoke('open_in_antigravity_agent', { path }),
    openInClaudeDesktop: (path: string) => invoke('open_in_claude_desktop', { path }),
    openInFigma: (pathOrUrl?: string) => invoke('open_in_figma', { pathOrUrl: pathOrUrl ?? null }),
    openInObsidian: (pathOrVault?: string) => invoke('open_in_obsidian', { pathOrVault: pathOrVault ?? null }),
    scrcpyMirror: (arg?: any) => invoke('scrcpy_mirror', { arg: arg ?? null }),
    scrcpyCaptureUi: (opts: any) => invoke('scrcpy_capture_ui', { opts: opts || {} }),
    scrcpyDeviceList: () => invoke('scrcpy_device_list'),

    // ── Symlink operations ──
    selectDirectory: (title?: string) => invoke('select_directory', { title: title ?? null }),
    checkSymlinkStatus: (opts: any) => invoke('symlink_check_status', { opts }),
    createSymlink: (opts: any) => invoke('symlink_create', { opts }),
    deleteSymlink: (opts: any) => invoke('symlink_delete', { opts }),
    scanSymlinks: (opts: any) => invoke('symlink_scan', { opts }),

    // ── Directory & Toolkit operations ──
    createDirectory: (dirPath: string) => invoke('dir_create', { dirPath }),
    pathExists: (path: string) => invoke('path_exists', { path }),
    checkToolkitStatus: (opts: any) => invoke('toolkit_check_status', { opts }),
    deployToolkit: (opts: any) => invoke('toolkit_deploy', { opts }),
    removeToolkit: (opts: any) => invoke('toolkit_remove', { opts }),
    getDefaultToolkitSources: () => invoke('toolkit_get_default_sources'),

    // ── BAKit: mobilerun MCP ──
    getMobilerunMcpStatus: (opts: any) => invoke('bakit_mcp_status', { opts }),
    registerMobilerunMcp: (opts: any) => invoke('bakit_mcp_register', { opts }),
    unregisterMobilerunMcp: (opts: any) => invoke('bakit_mcp_unregister', { opts }),
    unregisterGlobalMobilerunMcp: () => invoke('bakit_mcp_unregister_global'),

    // ── BAKit: mobilerun setup ──
    getMobilerunSetupStatus: () => invoke('mobilerun_setup_status'),
    installMobilerun: () => invoke('mobilerun_setup_install'),
    onMobilerunSetupLog: (callback: (line: string) => void) =>
      subscribeEvent<string>('mobilerun-setup:log', callback),

    // ── BAKit: figma MCP ──
    getFigmaMcpStatus: (opts: any) => invoke('bakit_figma_mcp_status', { opts }),
    registerFigmaMcp: (opts: any) => invoke('bakit_figma_mcp_register', { opts }),
    unregisterFigmaMcp: (opts: any) => invoke('bakit_figma_mcp_unregister', { opts }),

    // ── BAKit: AGENTS.md delegation block ──
    getAgentsMdBlockStatus: (opts: any) => invoke('bakit_agents_md_status', { opts }),
    applyAgentsMdBlock: (opts: any) => invoke('bakit_agents_md_apply', { opts }),
    removeAgentsMdBlock: (opts: any) => invoke('bakit_agents_md_remove', { opts }),

    // ── Project Metadata, Assets & ADB ──
    updateProjectMetadata: (projectPath: string, metadata: any) =>
      invoke('project_update_metadata', { projectPath, metadata }),
    addProjectApk: (projectPath: string, apk: any) =>
      invoke('project_add_apk', { projectPath, apk }),
    removeProjectApk: (projectPath: string, apkId: string) =>
      invoke('project_remove_apk', { projectPath, apkId }),
    addProjectCompetitor: (projectPath: string, competitor: any) =>
      invoke('project_add_competitor', { projectPath, competitor }),
    updateProjectCompetitor: (projectPath: string, competitor: any) =>
      invoke('project_update_competitor', { projectPath, competitor }),
    removeProjectCompetitor: (projectPath: string, competitorId: string) =>
      invoke('project_remove_competitor', { projectPath, competitorId }),
    linkCompetitorApk: (projectPath: string, competitorId: string, apk: any) =>
      invoke('project_link_competitor_apk', { projectPath, competitorId, apk }),
    unlinkCompetitorApk: (projectPath: string, competitorId: string) =>
      invoke('project_unlink_competitor_apk', { projectPath, competitorId }),
    detectCompetitorApp: (url: string) => invoke('competitor_detect_app', { url }),
    fetchCompetitorIcon: (opts: any) => invoke('competitor_fetch_icon', { opts }),
    syncBaProjectConfig: (opts: any) => invoke('project_sync_ba_config', { opts }),
    selectApkFile: () => invoke('select_apk_file'),
    getFileInfo: (filePath: string) => invoke('get_file_info', { filePath }),
    installApk: (opts: any) => invoke('adb_install_apk', { opts }),
    launchApp: (opts: any) => invoke('adb_launch_app', { opts }),

    // ── ReaKit / JADX Competitor Flow ──
    downloadCompetitorApk: (opts: any) => invoke('competitor_download_apk', { opts }),
    decompileCompetitorJadx: (opts: any) => invoke('competitor_decompile_jadx', { opts }),
    openJadxSource: (opts: any) => invoke('competitor_open_jadx_source', { opts }),
    getCompetitorReakitStatus: (opts: any) => invoke('competitor_get_reakit_status', { opts }),
    onCompetitorDecodeProgress: (callback: (data: any) => void) =>
      subscribeEvent<any>('competitor:decode-progress', callback),

    // ── Device Manager ──
    deviceList: () => invoke('device_list'),
    deviceGetActive: () => invoke('device_get_active'),
    deviceSetActive: (serial: string | null) => invoke('device_set_active', { serial }),
    deviceConnectWireless: (opts: any) => invoke('device_connect_wireless', { opts }),
    deviceDisconnectWireless: (opts: any) => invoke('device_disconnect_wireless', { opts }),
    deviceEnableTcpip: (opts: any) => invoke('device_enable_tcpip', { opts }),
    deviceReboot: (opts: any) => invoke('device_reboot', { opts }),
    deviceRestartServer: () => invoke('device_restart_server'),
    deviceMirror: (options?: any) => invoke('device_mirror', { options: options || {} }),
    deviceCaptureUi: (options: any) => invoke('device_capture_ui', { options }),
    deviceInstallApk: (opts: any) => invoke('device_install_apk', { opts }),
    deviceLaunchApp: (opts: any) => invoke('device_launch_app', { opts }),
    deviceSendKey: (opts: any) => invoke('device_send_key', { opts }),
    deviceSetupMobilerun: (opts: any) => invoke('device_setup_mobilerun', { opts }),
    deviceStreamStart: (opts?: any) => invoke('device_stream_start', { opts: opts || {} }),
    deviceStreamStop: (opts?: any) => invoke('device_stream_stop', { opts: opts || {} }),
    deviceStreamStatus: (opts?: any) => invoke('device_stream_status', { opts: opts || {} }),
    deviceStreamTouch: (opts: any) => invoke('device_stream_touch', { opts }),
    deviceStreamKey: (opts: any) => invoke('device_stream_key', { opts }),
    deviceStreamText: (opts: any) => invoke('device_stream_text', { opts }),
    deviceStreamScroll: (opts: any) => invoke('device_stream_scroll', { opts }),
    deviceStreamAction: (opts: any) => invoke('device_stream_action', { opts }),

    // ── Syncthing Project Sync ──
    syncthingGetState: () => invoke('syncthing_get_state'),
    syncthingConfigureRoot: (opts?: any) => invoke('syncthing_configure_root', { opts: opts || {} }),
    syncthingToggleProject: (opts: any) => invoke('syncthing_toggle_project', { opts }),
    syncthingRescan: (opts?: any) => invoke('syncthing_rescan', { opts: opts || {} }),
    syncthingStartDaemon: () => invoke('syncthing_start_daemon'),
    syncthingOpenWebUi: () => invoke('syncthing_open_web_ui'),
    syncthingResolveConflict: (opts: any) => invoke('syncthing_resolve_conflict', { opts }),
    syncthingImportDiscoveredProject: (opts: any) => invoke('syncthing_import_discovered_project', { opts }),
    onSyncthingUpdated: (callback: (payload: any) => void) =>
      subscribeEvent<any>('syncthing:updated', callback),

    // ── App Updates ──
    getUpdateState: () => invoke('update_get_state'),
    checkForUpdates: () => invoke('update_check'),
    downloadUpdate: (opts?: any) => invoke('update_download', { opts: opts || {} }),
    cancelUpdateDownload: () => invoke('update_cancel_download'),
    installUpdate: () => invoke('update_install'),
    revealUpdateFile: () => invoke('update_reveal_file'),
    openReleasePage: () => invoke('update_open_release_page'),
    onUpdateStateChanged: (callback: (state: any) => void) =>
      subscribeEvent<any>('update:state-changed', callback),
  };

  installTauriTitlebarAndLinkHandlers();
}
