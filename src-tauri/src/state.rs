use std::sync::Arc;

use crate::runtimes::AppPaths;
use crate::services::device::DeviceService;
use crate::services::device_stream::DeviceStreamService;
use crate::services::syncthing::SyncthingService;
use crate::services::update::UpdateService;
use crate::services::workspace_service::WorkspaceService;
use crate::services::workspace_store::WorkspaceConfigStore;

pub struct AppState {
    pub paths: Arc<AppPaths>,
    pub http: reqwest::Client,
    pub workspace_store: Arc<WorkspaceConfigStore>,
    pub workspace_service: Arc<WorkspaceService>,
    pub device_service: Arc<DeviceService>,
    pub device_stream_service: Arc<DeviceStreamService>,
    pub syncthing_service: Arc<SyncthingService>,
    pub update_service: Arc<UpdateService>,
}
