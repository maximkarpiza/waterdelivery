import * as Wails from "../bindings/waterdelivery/desktop/service";

type AnyObj = Record<string, any>;

function nativeBridge(): any {
  return (window as any).WaterNative || null;
}

async function nativeCall(method: string, payload: AnyObj = {}): Promise<any> {
  const n = nativeBridge();
  if (!n || typeof n[method] !== "function") {
    return { ok: false, error: "доступно только на Android" };
  }
  try {
    const raw = await n[method](JSON.stringify(payload));
    return typeof raw === "string" ? JSON.parse(raw) : raw;
  } catch (e: any) {
    return { ok: false, error: String(e?.message || e || "ошибка") };
  }
}

let mutationSerial = 0;
export const mutationCounter = () => mutationSerial;

export const GetState = () => Wails.GetState();
export const GetStateStamp = () => Wails.GetStateStamp();
export const SetServer = (serverUrl: string) => Wails.SetServer(serverUrl);
export const RequestAccess = (name: string, device: string, platform: string) =>
  Wails.RequestAccess(name, device, platform);
export const PollAccess = (userID: string, pollToken: string) =>
  Wails.PollAccess(userID, pollToken);
export const AdminLoginPassword = (login: string, password: string) =>
  Wails.AdminLoginPassword(login, password);
// Вход сотрудника/администратора по логину и паролю.
export const Login = (login: string, password: string) =>
  Wails.Login(login, password);
export const AdminLogin = (token: string) => Wails.AdminLogin(token);
export const Logout = () => Wails.Logout();
export const Sync = () => Wails.Sync();
export const Mutate = async (entity: string, data: string) => {
  mutationSerial++;
  try {
    return await Wails.Mutate(entity, data);
  } finally {
    mutationSerial++;
  }
};
export const MutateBatch = async (mutationsJSON: string) => {
  mutationSerial++;
  try {
    return await Wails.MutateBatch(mutationsJSON);
  } finally {
    mutationSerial++;
  }
};
export const History = () => Wails.History();
export const RefreshHistory = () => Wails.RefreshHistory();
export const AdminRequests = () => Wails.AdminRequests();
export const AdminApprove = (data: string) => Wails.AdminApprove(data);
export const AdminReject = (userID: string) => Wails.AdminReject(userID);
export const AdminPasswordStatus = () => Wails.AdminPasswordStatus();
export const AdminSetPassword = (password: string) =>
  Wails.AdminSetPassword(password);
export const AdminUnlock = (password: string) => Wails.AdminUnlock(password);
export const RoutePlan = (body: string) => Wails.RoutePlan(body);
export const AuditLog = () => Wails.AuditLog();

export const CheckUpdate = (force = false) => {
  const n = nativeBridge();
  if (n && typeof n.checkUpdate === "function")
    return nativeCall("checkUpdate", force ? { force: true } : {});
  return Wails.CheckUpdate();
};
export const DownloadInstallUpdate = (info: any) => {
  const n = nativeBridge();
  if (n && typeof n.downloadAndInstallUpdate === "function")
    return nativeCall("downloadAndInstallUpdate", {
      versionName: info?.versionName ?? "",
      versionCode: info?.versionCode ?? 0,
      notes: info?.notes ?? "",
      apkName: info?.apkName ?? "",
      apkUrl: info?.apkUrl ?? "",
      sizeBytes: info?.sizeBytes ?? 0,
    });
  return Wails.DownloadInstallUpdate(JSON.stringify(info));
};
export const StartUpdateDownload = (info: any) =>
  Wails.StartUpdateDownload(
    typeof info === "string" ? info : JSON.stringify(info),
  );
export const UpdateProgress = () => Wails.UpdateProgress();
export const InstallDownloadedUpdate = () => Wails.InstallDownloadedUpdate();
export const RequestNativePermissions = () =>
  nativeCall("requestNativePermissions");
export const ListCalls = (limit = 40) => nativeCall("listCalls", { limit });
export const SyncCalls = (hours = 24) => nativeCall("syncCalls", { hours });
export const MarkCallProcessed = (id: number) =>
  nativeCall("markCallProcessed", { id });
export const DeleteCall = (id: number) => nativeCall("deleteCall", { id });
export const OpenInstallPermission = () => nativeCall("openInstallPermission");
export const CanInstall = () => nativeCall("canInstall");
export const GetNativePermissions = () => nativeCall("getNativePermissions");
export const GetWidgetSummary = () => nativeCall("getWidgetSummary");
export const GetOrderSummary = () => nativeCall("getOrderSummary");
export const RefreshWidgets = () => nativeCall("refreshWidgets");
export const SetTheme = (dark: boolean) => nativeCall("setTheme", { dark });
export const Dial = (phone: string) => nativeCall("dial", { phone });
export const RefreshCalls = () => Wails.RefreshCalls();
export const SendCallDraft = (id: string) => Wails.SendCallDraft(id);
export const SendAllCallDrafts = () => Wails.SendAllCallDrafts();
export const UpdateCallDraft = (data: string) => Wails.UpdateCallDraft(data);
export const CopyCallDraft = (id: string) => Wails.CopyCallDraft(id);
export const DeleteCallDraft = (id: string) => Wails.DeleteCallDraft(id);
