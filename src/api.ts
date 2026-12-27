import { invoke } from "@tauri-apps/api/core";

export type Role = "admin" | "dispatcher" | "courier" | "helper";

export interface User {
  id: string;
  name: string;
  login?: string;
  roles: Role[];
  permissions?: {
    show_phone?: boolean;
    kanban?: boolean;
    [k: string]: unknown;
  };
  ratePerBottle?: number;
  courierId?: string;
  status?: string;
  deleted?: boolean;
  hasPassword?: boolean;
  createdAt?: number;
  updatedAt?: number;
  lastSeenAt?: number;
  lastLoginAt?: number;
  hasSession?: boolean;
}

export interface Address {
  id: string;
  canonical: string;
  phones?: string[];
  aliases?: string[];
  districtId?: string;
  pricePerBottle?: number | null;
  defaults?: Record<string, any>;
  notes?: string;
  isOrg?: boolean;
  deleted?: boolean;
  updatedAt?: number;
}

export interface District {
  id: string;
  name: string;
  deleted?: boolean;
}

export interface Pump {
  id: string;
  name: string;
  deleted?: boolean;
}

export interface OrderHistoryEntry {
  at: number;
  authorId?: string;
  authorName?: string;
  seq?: number;
  changes?: Record<string, any>;
}

export interface Order {
  id: string;
  addressId?: string;
  addressText?: string;
  district?: string;
  phone?: string;
  payment?: "cash" | "cashless" | "terminal" | string;
  paymentDetails?: string;
  deliveryDate?: string;
  kind?: "water" | "pump" | "exchange" | string;
  bottles?: number;
  pumpId?: string;
  pumpQty?: number;
  depositBottles?: number;
  deposit?: number;
  priceTotal?: number;
  pricePerBottle?: number | null;
  courierId?: string;
  routeSeq?: number;
  status?: string;
  note?: string;
  isOrg?: boolean;
  sendPhone?: boolean;
  callAuto?: boolean;
  callAt?: number;
  copyOf?: string;
  createdAt?: number;
  updatedAt?: number;
  sentAt?: number;
  receivedAt?: number;
  viewedAt?: number;
  deliveredAt?: number;
  deleted?: boolean;
  createdBy?: string;
  history?: OrderHistoryEntry[];
  [k: string]: any;
}

export interface Expense {
  id: string;
  userId: string;
  amount: number;
  purpose?: string;
  date: string;
  deleted?: boolean;
  createdAt?: number;
  updatedAt?: number;
}

export interface Deduction {
  id: string;
  userId: string;
  amount: number;
  date: string;
  note?: string;
  deleted?: boolean;
}

export interface Shift {
  userId: string;
  date: string;
  openedAt?: number;
  closedAt?: number;
  updatedAt?: number;
  [k: string]: any;
}

export interface CallItem {
  id?: string;
  sharedId?: string;
  userId?: string;
  userName?: string;
  phone: string;
  name?: string;
  type?: string;
  incomingAt: number;
  durationSec?: number;
  processed?: boolean;
  updatedAt?: number;
  localId?: number | null;
  deleted?: boolean;
  resolvedBy?: string;
  resolvedAt?: number;
}

export interface Snapshot {
  rev: number;
  serverTime: number;
  me: User;
  users: User[];
  districts: District[];
  pumps: Pump[];
  addresses: Address[];
  orders: Order[];
  expenses: Expense[];
  deductions: Deduction[];
  shifts: Shift[];
  settings: Record<string, string>;
  calls?: CallItem[];
}

export interface AppState {
  serverUrl: string;
  hasToken: boolean;
  offlineAdmin?: boolean;
  snapshot: Snapshot | null;
  pendingCount: number;
  lastSyncAt: number;
  lastError: string;
  callDrafts: Order[];
  draftsRev: number;
}

export interface Mutation {
  entity: string;
  data: Record<string, any>;
}

export interface AppInfo {
  version: string;
  platform: "windows" | "android";
  dataDir: string;
}

export function isTauri(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

export async function api<T = any>(method: string, ...args: any[]): Promise<T> {
  if (!isTauri()) {
    const mock = await import("./devMock");
    return mock.mockApi(method, args) as Promise<T>;
  }
  return invoke<T>("wd_api", { method, args });
}

export async function nativeCall<T = any>(
  command: string,
  payload: Record<string, any> = {},
): Promise<T> {
  if (!isTauri())
    return { ok: false, error: "доступно только на Android" } as T;
  return api<T>("native", command, payload);
}

export function isAndroidRuntime(): boolean {
  if (typeof navigator !== "undefined" && /Android/i.test(navigator.userAgent))
    return true;
  return false;
}

export function errText(e: unknown): string {
  if (e && typeof e === "object" && "message" in (e as any))
    return String((e as any).message);
  return String(e ?? "Неизвестная ошибка");
}
