import { invoke } from "@tauri-apps/api/core";

export const GetState = () => invoke<string>("get_state");
export const SetServer = (serverUrl: string) =>
  invoke<string>("set_server", { serverUrl });
export const RequestAccess = (name: string, device: string, platform: string) =>
  invoke<string>("request_access", { name, device, platform });
export const PollAccess = (userID: string, pollToken: string) =>
  invoke<string>("poll_access", { userId: userID, pollToken });
export const AdminLoginPassword = (login: string, password: string) =>
  invoke<string>("admin_login_password", { login, password });
export const AdminLogin = (token: string) =>
  invoke<string>("admin_login", { token });
export const Logout = () => invoke<string>("logout");
export const Sync = () => invoke<string>("sync");
export const Mutate = (entity: string, data: string) =>
  invoke<string>("mutate", { entity, data });
export const MutateBatch = (mutationsJSON: string) =>
  invoke<string>("mutate_batch", { mutationsJson: mutationsJSON });
export const History = () => invoke<string>("history");
export const RefreshHistory = () => invoke<string>("refresh_history");
export const AdminRequests = () => invoke<string>("admin_requests");
export const AdminApprove = (data: string) =>
  invoke<string>("admin_approve", { data });
export const AdminReject = (userID: string) =>
  invoke<string>("admin_reject", { userId: userID });
export const RoutePlan = (body: string) =>
  invoke<string>("route_plan", { body });
export const AuditLog = () => invoke<string>("audit_log");

export const CheckUpdate = () => invoke<any>("check_update");
export const DownloadInstallUpdate = (info: any) =>
  invoke<any>("download_install_update", {
    versionName: info?.versionName ?? "",
    versionCode: info?.versionCode ?? 0,
    notes: info?.notes ?? "",
    apkName: info?.apkName ?? "",
    apkUrl: info?.apkUrl ?? "",
    sizeBytes: info?.sizeBytes ?? 0,
  });
export const RequestNativePermissions = () =>
  invoke<any>("request_native_permissions");
