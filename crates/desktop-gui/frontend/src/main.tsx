import { Component, Fragment, StrictMode, createContext, useCallback, useContext, useEffect, useRef, useState, type ErrorInfo, type KeyboardEvent, type MouseEvent as ReactMouseEvent, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import "@fontsource-variable/geist/wght.css";
import { invoke } from "@tauri-apps/api/core";
import { getVersion } from "@tauri-apps/api/app";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { open } from "@tauri-apps/plugin-dialog";
import QRCode from "qrcode";
import {
  BatteryCharging,
  ChevronDown,
  ChevronRight,
  CircleHelp,
  Code2,
  Download,
  Feather,
  FileText,
  MessageSquarePlus,
  MonitorSmartphone,
  Package,
  Plus,
  QrCode,
  Send as LucideSend,
  Shield,
  SlidersHorizontal,
  Smartphone,
  Upload,
  Wifi,
  X,
  Zap,
} from "lucide-react";
import {
  ArrowLeft24Regular,
  ArrowSync20Regular,
  Add24Regular,
  Battery124Regular,
  Bluetooth20Regular,
  Call24Filled,
  Call24Regular,
  Chat24Regular,
  ChartMultiple24Regular,
  CellularData124Regular,
  Clipboard20Regular,
  Dismiss24Regular,
  DismissCircle24Regular,
  DocumentFolder24Regular,
  Folder24Regular,
  FolderOpen24Regular,
  Home24Regular,
  MusicNote220Regular,
  Pause24Regular,
  Play24Regular,
  Prohibited20Regular,
  Settings24Regular,
  Search24Regular,
  Send20Filled,
  Speaker220Regular,
  Phone20Regular,
  Wifi124Regular,
} from "@fluentui/react-icons";
import {
  Button,
  Caption1,
  Card,
  Dropdown,
  FluentProvider,
  Input,
  makeStyles,
  MessageBar,
  MessageBarBody,
  Option,
  ProgressBar,
  Spinner,
  Switch,
  Text,
  Tooltip,
  Title1,
  webDarkTheme,
  webLightTheme,
} from "@fluentui/react-components";
import "@fontsource/plus-jakarta-sans/latin-400.css";
import "@fontsource/plus-jakarta-sans/latin-500.css";
import "@fontsource/plus-jakarta-sans/latin-600.css";
import "@fontsource/plus-jakarta-sans/latin-700.css";
import "./styles.css";
import releaseNotesMarkdown from "../../../../docs/RELEASE_NOTES_0.1.0.md?raw";
import { aboutDocumentBodies, type AboutDocument } from "./aboutDocuments";
import { troubleshootingGuides, troubleshootingGuidesById, type TroubleshootingGuide, type TroubleshootingGuideId } from "./troubleshootingGuides";

const echoLogo = new URL("./assets/echo-logo.png", import.meta.url).href;
const feedbackRecipient = (import.meta as ImportMeta & { env?: { VITE_ECHO_FEEDBACK_EMAIL?: string } }).env?.VITE_ECHO_FEEDBACK_EMAIL?.trim() || "emmanueloyebamiji03@gmail.com";
const discordInviteUrl = "https://discord.gg/52WSEhNZY";
const defaultDesktopSettings: DesktopSettings = { desktopNotifications: true, notificationSound: "Windows Default / Subdued Chime", privacyMode: false, launchOnStartup: false, theme: "System", cliControlEnabled: true, notificationsSync: true, messages: true, calls: true, files: true, audio: true, deviceFeatures: {}, receivedFilesLocation: null };
const OPENED_SMS_THREADS_STORAGE_KEY = "echo.sms.openedThreadSnapshots";

type View = "overview" | "files" | "messages" | "calls" | "settings";
type Status = { owner: string; control: number; state: string; device_id: string; fingerprint: string };
type PairingQrTarget = { payload: string; fingerprint: string };
type PairingQr = PairingQrTarget & { svg: string };
type DirectoryEntry = { name: string; is_dir: boolean; size_bytes: number; modified_unix: number };
type SmsThreadSummary = { thread_id: string; display_name: string; last_body: string; timestamp_unix: number; unread_count: number };
type SmsMessage = { id: string; address: string; body: string; timestamp_unix: number; outgoing: boolean };
type SmsMessagesUpdate = { thread_id: string; messages: SmsMessage[] };
type SmsSubscription = { subscription_id: number; slot_index: number; display_name: string; carrier_name: string; is_default: boolean };
type SimSignal = { subscription_id: number; slot_index: number; carrier_name: string; signal_level: number };
type DeviceTelemetry = { battery_level: number; is_charging: boolean; wifi_connected: boolean; bluetooth_enabled: boolean; sim_signals: SimSignal[]; do_not_disturb_enabled: boolean; sound_profile: "normal" | "vibrate" | "silent"; media_playing: boolean; find_phone_active: boolean };
type DeviceFeatures = { notificationsSync: boolean; messages: boolean; calls: boolean; files: boolean; clipboardSync: boolean; audio: boolean };
type PairedDevice = { deviceId: string; name: string; active: boolean };
type CliStatus = { installed: boolean; path: string | null };
type DesktopSettings = { desktopNotifications: boolean; notificationSound: string; privacyMode: boolean; launchOnStartup: boolean; theme: "Dark" | "Light" | "System"; cliControlEnabled: boolean; notificationsSync: boolean; messages: boolean; calls: boolean; files: boolean; audio: boolean; deviceFeatures: Record<string, DeviceFeatures>; receivedFilesLocation: string | null };
type FeedbackReportPayload = { path: string; included_log_files: string[] };
type MediaPreview = { src: string; path: string };
type OpenedThreadSnapshot = { timestamp: number; lastBody: string };
type QuickAction = "toggle_do_not_disturb" | "cycle_sound_profile" | "toggle_media_controls" | "find_my_phone";
type QuickActionResult = { action: QuickAction; success: boolean; message: string };
type ConnectionPresentationState = "connected" | "discovering" | "connecting" | "disconnected";
type CallLogEntry = { number: string; contact_name?: string | null; timestamp_unix: number; duration_seconds: number; direction: "incoming" | "outgoing" | "missed" };
type NotificationAction = { action_id: string; title: string };
type NotificationData = { id: string; package_name: string; app_name: string; title: string; body: string; timestamp_unix: number; app_icon_base64?: string | null; can_reply: boolean; actions: NotificationAction[] };
type EchoEvent = {
  kind: string;
  message: string;
  device_name?: string;
  state?: string;
  pairing_code?: string;
  fingerprint?: string;
  path?: string;
  entries?: DirectoryEntry[];
  thumbnail_bytes?: number[];
  transfer_id?: string;
  bytes_done?: number;
  bytes_total?: number;
  notification_id?: string;
  app_name?: string;
  title?: string;
  body?: string;
  timestamp_unix?: number;
  package_name?: string;
  app_icon_base64?: string | null;
  can_reply?: boolean;
  notification_actions?: NotificationAction[];
  notifications?: NotificationData[];
  telemetry?: DeviceTelemetry;
  quick_action?: QuickAction;
  action_success?: boolean;
  received_at?: number;
};

type ContextMenuItem = { label: string; onSelect: () => void; disabled?: boolean; destructive?: boolean; separator?: boolean };
type ContextMenuState = { x: number; y: number; items: ContextMenuItem[] };
type ContextMenuApi = { open: (event: ReactMouseEvent, items: ContextMenuItem[]) => void; close: () => void };
const ContextMenuContext = createContext<ContextMenuApi | null>(null);

function useContextMenu() {
  const context = useContext(ContextMenuContext);
  if (!context) throw new Error("Context menu is unavailable outside the Echo app");
  return context;
}

function ContextMenu({ menu, onClose }: { menu: ContextMenuState | null; onClose: () => void }) {
  useEffect(() => {
    if (!menu) return;
    const closeOnPointerDown = (event: PointerEvent) => {
      const target = event.target as Element | null;
      if (!target?.closest(".echo-context-menu")) onClose();
    };
    const closeOnKeyDown = (event: globalThis.KeyboardEvent) => {
      if (event.key === "Escape") onClose();
    };
    window.addEventListener("pointerdown", closeOnPointerDown);
    window.addEventListener("keydown", closeOnKeyDown);
    return () => {
      window.removeEventListener("pointerdown", closeOnPointerDown);
      window.removeEventListener("keydown", closeOnKeyDown);
    };
  }, [menu, onClose]);
  if (!menu) return null;
  return <div className="echo-context-menu" role="menu" style={{ left: Math.min(menu.x, Math.max(8, window.innerWidth - 236)), top: Math.min(menu.y, Math.max(8, window.innerHeight - Math.min(420, menu.items.length * 38 + 12))) }} onContextMenu={(event) => event.preventDefault()} onPointerDown={(event) => event.stopPropagation()}>
    {menu.items.map((item, index) => item.separator ? <div className="echo-context-separator" role="separator" key={`separator-${index}`} /> : <button key={`${item.label}-${index}`} type="button" role="menuitem" disabled={item.disabled} className={item.destructive ? "destructive" : undefined} onClick={() => { if (!item.disabled) { item.onSelect(); onClose(); } }}>{item.label}</button>)}
  </div>;
}

function presentationStateFor(status: string | undefined): ConnectionPresentationState {
  if (status === "Connected") return "connected";
  if (status === "Connecting") return "connecting";
  if (status === "Discovering" || status === "Reconnecting" || status === "Idle" || status === "Starting" || !status) return "discovering";
  return "disconnected";
}

const tabs: { id: View; label: string; icon: typeof Home24Regular }[] = [
  { id: "overview", label: "Overview", icon: Home24Regular },
  { id: "files", label: "Files", icon: Folder24Regular },
  { id: "messages", label: "Messages", icon: Chat24Regular },
  { id: "calls", label: "Calls", icon: Call24Regular },
  { id: "settings", label: "Settings", icon: Settings24Regular },
];

const useStyles = makeStyles({
  app: { display: "flex", height: "100vh", minWidth: "980px", overflow: "hidden", backgroundColor: "var(--echo-bg)", color: "var(--echo-text)" },
  sidebar: { width: "377px", height: "100vh", minHeight: 0, flexShrink: 0, display: "flex", flexDirection: "column", padding: "13px 28px 20px", overflow: "hidden", backgroundColor: "var(--echo-surface)", borderRight: "1px solid var(--echo-border)" },
  brand: { marginBottom: "4px", fontFamily: "'Plus Jakarta Sans', sans-serif", fontSize: "24px", fontWeight: 600 },
  tagline: { color: "var(--echo-subtle)" },
  device: { marginTop: "22px", padding: "16px", flexShrink: 0, backgroundColor: "var(--echo-surface-raised)", border: "1px solid var(--echo-border)", borderRadius: "16px" },
  deviceHeader: { display: "grid", gridTemplateColumns: "52px minmax(0, 1fr)", alignItems: "center", gap: "12px" },
  deviceAvatar: { width: "44px", height: "44px", display: "grid", placeItems: "center", borderRadius: "50%", color: "var(--echo-accent)", backgroundColor: "var(--echo-surface-container)" },
  deviceName: { fontSize: "16px", fontWeight: 600, color: "var(--echo-text)" },
  deviceState: { display: "flex", alignItems: "center", gap: "6px", marginTop: "3px", color: "#3ecf6e", fontSize: "13px" },
  notifications: { display: "flex", flexDirection: "column", minHeight: 0, flex: 1, marginTop: "18px", overflow: "hidden" },
  sectionLabel: { color: "var(--echo-subtle)", fontSize: "11px", letterSpacing: "0.04em", textTransform: "uppercase" },
  empty: { marginTop: "18px", color: "var(--echo-subtle)", fontSize: "14px" },
  sidebarFooter: { display: "flex", flexDirection: "column", gap: "2px", marginTop: "auto" },
  footerButton: { justifyContent: "flex-start", color: "var(--echo-muted)" },
  workspace: { flex: 1, minWidth: 0, minHeight: 0, display: "flex", flexDirection: "column", overflow: "hidden", backgroundColor: "var(--echo-bg)" },
  tabs: { display: "flex", alignItems: "stretch", height: "62px", padding: "0 34px", borderBottom: "1px solid var(--echo-border)" },
  tab: { display: "flex", alignItems: "center", gap: "8px", marginRight: "10px", padding: "0 16px", color: "var(--echo-subtle)", border: 0, borderBottom: "2px solid transparent", background: "transparent", cursor: "pointer" },
  tabActive: { color: "var(--echo-accent)", borderBottomColor: "var(--echo-accent)" },
  content: { width: "100%", height: "100%", maxWidth: "1100px", minHeight: 0, flex: 1, display: "flex", flexDirection: "column", overflow: "hidden", margin: "0 auto", padding: "8px 40px 0" },
  hero: { display: "flex", flexDirection: "column", alignItems: "center", justifyContent: "center", minHeight: "420px", padding: "42px 20px 20px", textAlign: "center" },
  heroTitle: { marginTop: "30px", marginBottom: "10px", fontSize: "24px", fontWeight: 600 },
  heroText: { maxWidth: "340px", color: "var(--echo-subtle)", lineHeight: 1.625 },
  primaryAction: { marginTop: "30px", height: "44px", padding: "0 40px", backgroundColor: "#3ecf6e", color: "#0e1a12" },
  section: { marginTop: "4px", paddingTop: "26px", borderTop: "1px solid var(--echo-border)" },
  sectionTitle: { marginBottom: "6px", fontSize: "16px", fontWeight: 600 },
  muted: { color: "var(--echo-subtle)" },
  activity: { display: "flex", flexDirection: "column", marginTop: "14px" },
  activityRow: { display: "flex", alignItems: "center", gap: "16px", minHeight: "74px", padding: "14px 0", borderBottom: "1px solid var(--echo-border)" },
  activityIcon: { width: "36px", height: "36px", display: "grid", placeItems: "center", flexShrink: 0, color: "var(--echo-accent)", backgroundColor: "var(--echo-surface-container)", borderRadius: "6px" },
  activityCopy: { flex: 1, minWidth: 0 },
  activityTitle: { display: "block", color: "var(--echo-text)", fontSize: "14px", fontWeight: 500 },
  activityDetail: { display: "block", marginTop: "2px", color: "var(--echo-subtle)", fontSize: "12px" },
  activityTime: { flexShrink: 0, color: "var(--echo-subtle)", fontSize: "12px" },
  notificationList: { minHeight: 0, display: "flex", flexDirection: "column", gap: "10px", overflowY: "auto", marginTop: "12px", paddingRight: "2px" },
  notificationItem: { padding: "8px 0", borderBottom: "1px solid var(--echo-border)" },
  notificationTitle: { display: "block", color: "var(--echo-text)", fontSize: "13px", fontWeight: 600, overflowWrap: "anywhere" },
  notificationBody: { display: "-webkit-box", marginTop: "2px", overflow: "hidden", color: "var(--echo-muted)", fontSize: "12px", lineHeight: 1.45, overflowWrap: "anywhere", WebkitBoxOrient: "vertical", WebkitLineClamp: 2 },
  notificationCard: { display: "flex", flexDirection: "column", flexShrink: 0, gap: "7px", padding: "12px", backgroundColor: "var(--echo-surface-raised)", border: "1px solid var(--echo-border)", borderRadius: "13px" },
  notificationHeader: { display: "flex", alignItems: "center", gap: "9px" },
  notificationIcon: { width: "26px", height: "26px", flexShrink: 0, borderRadius: "7px" },
  notificationHeaderText: { flex: 1, minWidth: 0, color: "var(--echo-text)", fontSize: "12px", fontWeight: 600, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" },
  notificationTime: { color: "var(--echo-subtle)", fontSize: "10px" },
  notificationActions: { display: "flex", flexWrap: "wrap", gap: "6px" },
  notificationReply: { display: "flex", gap: "6px", alignItems: "center" },
  panel: { padding: "28px", backgroundColor: "var(--echo-surface)", border: "1px solid var(--echo-border)", borderRadius: "8px" },
  panelTitle: { marginBottom: "12px", fontSize: "24px", fontWeight: 600 },
});

class AppErrorBoundary extends Component<{ children: ReactNode }, { error: Error | null }> {
  state: { error: Error | null } = { error: null };

  static getDerivedStateFromError(error: Error) {
    return { error };
  }

  componentDidCatch(error: Error, info: ErrorInfo) {
    console.error("Echo desktop renderer failed", error, info);
  }

  render() {
    if (this.state.error) return <main className="renderer-error" role="alert"><h1>Echo needs to restart</h1><p>The desktop interface hit an unexpected error. Restart Echo to reconnect safely.</p><code>{this.state.error.message}</code></main>;
    return this.props.children;
  }
}

function App() {
  const styles = useStyles();
  const [view, setView] = useState<View>("overview");
  const [status, setStatus] = useState<Status | null>(null);
  const [events, setEvents] = useState<EchoEvent[]>([]);
  const [notifications, setNotifications] = useState<NotificationData[]>([]);
  const [pairing, setPairing] = useState<EchoEvent | null>(null);
  const [pairingAction, setPairingAction] = useState<"confirm_pairing" | "reject_pairing" | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [telemetry, setTelemetry] = useState<DeviceTelemetry | null>(null);
  const [telemetryUpdatedAt, setTelemetryUpdatedAt] = useState<number | null>(null);
  const [phoneName, setPhoneName] = useState("Echo Phone");
  const [actionMessage, setActionMessage] = useState<string | null>(null);
  const [pendingQuickAction, setPendingQuickAction] = useState<QuickAction | null>(null);
  const [connectionActionPending, setConnectionActionPending] = useState<"toggle" | "restart" | null>(null);
  const [pairingQr, setPairingQr] = useState<PairingQr | null>(null);
  const [desktopSettings, setDesktopSettings] = useState<DesktopSettings>(defaultDesktopSettings);
  const [systemLightTheme, setSystemLightTheme] = useState(() => window.matchMedia("(prefers-color-scheme: light)").matches);
  const [contextMenu, setContextMenu] = useState<ContextMenuState | null>(null);
  const [clipboardSync, setClipboardSyncState] = useState(
    () => window.localStorage.getItem("echo.clipboardSync") === "true",
  );
  const [clipboardSyncReady, setClipboardSyncReady] = useState(false);
  const rejectPairingRef = useRef<HTMLButtonElement | null>(null);
  const confirmPairingRef = useRef<HTMLButtonElement | null>(null);
  const clearActivityEvent = useCallback((event: EchoEvent) => {
    setEvents((current) => current.filter((candidate) => candidate !== event));
  }, []);
  const clearRecentActivity = useCallback(() => {
    setEvents((current) => current.filter((event) => !isRecentActivityEvent(event)));
  }, []);

  const openContextMenu = useCallback((event: ReactMouseEvent, items: ContextMenuItem[]) => {
    if (items.length === 0) return;
    event.preventDefault();
    setContextMenu({ x: event.clientX, y: event.clientY, items });
  }, []);
  const closeContextMenu = useCallback(() => setContextMenu(null), []);

  useEffect(() => {
    const navigate = (event: Event) => {
      const view = (event as CustomEvent<View>).detail;
      if (tabs.some((tab) => tab.id === view)) setView(view);
    };
    window.addEventListener("echo:navigate", navigate);
    return () => window.removeEventListener("echo:navigate", navigate);
  }, []);

  useEffect(() => {
    void invoke<PairingQrTarget>("pairing_qr")
      .then((target) => QRCode.toString(target.payload, {
        type: "svg",
        margin: 1,
        width: 320,
        color: { dark: "#111315", light: "#ffffff" },
      }).then((svg) => setPairingQr({ ...target, svg })))
      .catch((reason) => setError(String(reason)));
  }, []);

  useEffect(() => {
    void invoke<DesktopSettings>("desktop_settings")
      .then(setDesktopSettings)
      .catch((reason) => setError(String(reason)));
  }, []);

  useEffect(() => {
    const media = window.matchMedia("(prefers-color-scheme: light)");
    const applyTheme = () => {
      const light = desktopSettings.theme === "Light" || (desktopSettings.theme === "System" && media.matches);
      setSystemLightTheme(media.matches);
      document.documentElement.dataset.echoTheme = light ? "light" : "dark";
      const nativeTheme = desktopSettings.theme === "System" ? null : (light ? "light" : "dark");
      void getCurrentWindow().setTheme(nativeTheme).catch((reason) => setError(String(reason)));
    };
    applyTheme();
    media.addEventListener("change", applyTheme);
    return () => media.removeEventListener("change", applyTheme);
  }, [desktopSettings.theme]);

  useEffect(() => {
    let unlisten: (() => void) | undefined;
    let unlistenTelemetry: (() => void) | undefined;
    let unlistenAction: (() => void) | undefined;
    let cancelled = false;
    void listen<DeviceTelemetry>("echo://device-telemetry", (event) => {
      setTelemetry(event.payload);
      setTelemetryUpdatedAt(Date.now());
    }).then((cleanup) => {
      if (cancelled) cleanup(); else unlistenTelemetry = cleanup;
    });
    void listen<QuickActionResult>("echo://quick-action-result", (event) => {
      setPendingQuickAction(null);
      if (event.payload.success) {
        setActionMessage(event.payload.message);
        setError(null);
      } else {
        setError(event.payload.message);
      }
    }).then((cleanup) => {
      if (cancelled) cleanup(); else unlistenAction = cleanup;
    });
    listen<EchoEvent>("echo://event", (event) => {
      const receivedEvent = { ...event.payload, received_at: Date.now() };
      setEvents((current) => [receivedEvent, ...current].slice(0, 80));
      if (receivedEvent.kind === "notification-posted" && receivedEvent.notification_id) {
        const notification: NotificationData = {
          id: receivedEvent.notification_id,
          package_name: event.payload.package_name ?? "",
          app_name: event.payload.app_name ?? event.payload.package_name ?? "Notification",
          title: event.payload.title ?? "",
          body: event.payload.body ?? "",
          timestamp_unix: event.payload.timestamp_unix ?? 0,
          app_icon_base64: event.payload.app_icon_base64,
          can_reply: event.payload.can_reply ?? false,
          actions: event.payload.notification_actions ?? [],
        };
        setNotifications((current) => newestNotificationsFirst([notification, ...current.filter((item) => item.id !== notification.id)]));
      }
      if (event.payload.kind === "notification-dismissed" && event.payload.notification_id) {
        setNotifications((current) => current.filter((item) => item.id !== event.payload.notification_id));
      }
      if (event.payload.kind === "notification-sync" && event.payload.notifications) {
        setNotifications(newestNotificationsFirst(event.payload.notifications));
      }
      if (event.payload.kind === "device-info" && event.payload.device_name?.trim()) {
        setPhoneName(event.payload.device_name.trim());
      }
      if (event.payload.kind === "error" && !event.payload.path) setError(event.payload.message);
      if (event.payload.kind === "pairing-required") setPairing(event.payload);
      if (event.payload.kind === "pairing-confirmed" || event.payload.kind === "pairing-rejected") {
        setPairing(null);
        setPairingAction(null);
        setActionMessage(event.payload.kind === "pairing-confirmed" ? "Device pairing confirmed." : "Pairing request rejected.");
      }
      if (event.payload.state) setStatus((current) => current ? { ...current, state: event.payload.state! } : current);
    }).then((cleanup) => {
      if (cancelled) cleanup(); else unlisten = cleanup;
      return invoke<Status>("desktop_status");
    }).then(setStatus)
      .then(() => invoke<EchoEvent | null>("pending_pairing"))
      .then((pending) => { if (pending) setPairing(pending); })
      .then(() => invoke<NotificationData[]>("cached_notifications"))
      .then((cached) => setNotifications(newestNotificationsFirst(cached)))
      .catch((reason) => setError(String(reason)))
      .finally(() => setLoading(false));
    return () => {
      cancelled = true;
      unlisten?.();
      unlistenTelemetry?.();
      unlistenAction?.();
    };
  }, []);

  useEffect(() => {
    const legacyValue = window.localStorage.getItem("echo.clipboardSync") === "true";
    void invoke<boolean | null>("clipboard_sync_enabled")
      .then((persistedValue) => {
        setClipboardSyncState(persistedValue ?? legacyValue);
        setClipboardSyncReady(true);
      })
      .catch((reason) => setError(String(reason)));
  }, []);

  useEffect(() => {
    if (!clipboardSyncReady) return;
    window.localStorage.setItem("echo.clipboardSync", String(clipboardSync));
    void invoke("set_clipboard_sync", { enabled: clipboardSync }).catch((reason) => setError(String(reason)));
  }, [clipboardSync, clipboardSyncReady]);

  async function pair(action: "confirm_pairing" | "reject_pairing") {
    setPairingAction(action);
    try {
      await invoke(action);
      setActionMessage(action === "confirm_pairing" ? "Confirming the pairing on Echo Phone…" : "Rejecting the pairing request…");
    } catch (reason) {
      setPairingAction(null);
      setError(String(reason));
    }
  }

  const connected = status?.state === "Connected";
  const deviceId = status?.device_id.slice(0, 8) ?? "...";
  const useLightTheme = desktopSettings.theme === "Light" || (desktopSettings.theme === "System" && systemLightTheme);
  const liveConnectionState = presentationStateFor(status?.state);

  useEffect(() => {
    if (!connected) {
      return;
    }
    void invoke<string | null>("connected_device_name")
      .then((name) => { if (name?.trim()) setPhoneName(name.trim()); })
      .catch((reason) => setError(String(reason)));
    void invoke<DesktopSettings>("desktop_settings")
      .then(setDesktopSettings)
      .catch((reason) => setError(String(reason)));
    void invoke<boolean | null>("clipboard_sync_enabled")
      .then((enabled) => { if (enabled !== null) setClipboardSyncState(enabled); })
      .catch((reason) => setError(String(reason)));
  }, [connected]);

  useEffect(() => {
    if (!actionMessage) return;
    const timer = window.setTimeout(() => setActionMessage(null), 4_000);
    return () => window.clearTimeout(timer);
  }, [actionMessage]);

  useEffect(() => {
    if (!connected) {
      setTelemetry(null);
      return;
    }
    const refresh = () => void invoke("request_device_telemetry").catch((reason) => setError(String(reason)));
    refresh();
    const timer = window.setInterval(refresh, 15_000);
    return () => window.clearInterval(timer);
  }, [connected]);

  async function runQuickAction(action: QuickAction) {
    setActionMessage(null);
    setPendingQuickAction(action);
    try {
      await invoke("trigger_quick_action", { action });
    } catch (reason) {
      setPendingQuickAction(null);
      setError(String(reason));
    }
  }

  async function setConnectionEnabled(enabled: boolean) {
    setConnectionActionPending("toggle");
    try {
      await invoke<string>("set_connection_enabled", { enabled });
      setStatus(await invoke<Status>("desktop_status"));
      setError(null);
      setActionMessage(enabled ? "Connecting to Echo Phone…" : "Echo Phone disconnected on this desktop.");
    } catch (reason) {
      setError(String(reason));
    } finally {
      setConnectionActionPending(null);
    }
  }

  async function connectDevice(deviceId: string) {
    setConnectionActionPending("toggle");
    try {
      await invoke<string>("connect_device", { deviceId });
      setStatus(await invoke<Status>("desktop_status"));
      setError(null);
      setActionMessage("Looking for the selected Echo Phone…");
    } catch (reason) {
      setError(String(reason));
    } finally {
      setConnectionActionPending(null);
    }
  }

  async function restartConnection() {
    setConnectionActionPending("restart");
    try {
      await invoke<string>("restart_connection");
      setStatus(await invoke<Status>("desktop_status"));
      setError(null);
      setActionMessage("Restarting discovery for Echo Phone…");
    } catch (reason) {
      setError(String(reason));
    } finally {
      setConnectionActionPending(null);
    }
  }

  async function updateSettings(patch: Partial<DesktopSettings>) {
    const previous = desktopSettings;
    const next = { ...previous, ...patch };
    setDesktopSettings(next);
    try {
      setDesktopSettings(await invoke<DesktopSettings>("update_desktop_settings", { settings: next }));
      setError(null);
    } catch (reason) {
      setDesktopSettings(previous);
      setError(String(reason));
    }
  }

  function handlePairingKeyDown(event: KeyboardEvent) {
    if (!pairing || pairingAction) return;
    if (event.key === "Escape") {
      event.preventDefault();
      void pair("reject_pairing");
    }
    if (event.key === "Tab") {
      event.preventDefault();
      (event.shiftKey ? confirmPairingRef : rejectPairingRef).current?.focus();
    }
  }

  return (
    <ContextMenuContext.Provider value={{ open: openContextMenu, close: closeContextMenu }}>
    <FluentProvider
      theme={useLightTheme ? webLightTheme : webDarkTheme}
      className={styles.app}
      onContextMenu={(event) => {
        if (event.defaultPrevented) return;
        const target = event.target as HTMLElement | null;
        if (target?.closest("input, textarea, select, [contenteditable='true'], .fui-Input__input, .fui-Dropdown__button")) return;
        event.preventDefault();
        const selectedText = window.getSelection()?.toString().trim() ?? "";
        openContextMenu(event, [{ label: "Copy selected text", onSelect: () => void navigator.clipboard?.writeText(selectedText), disabled: !selectedText }]);
      }}
    >
      <aside className={styles.sidebar}>
        <Title1 className={styles.brand}>Echo</Title1>
        <Caption1 className={styles.tagline}>Your devices, quietly connected.</Caption1>
        <DeviceStatusCard
          styles={styles}
          connected={connected}
          connectionState={liveConnectionState}
          deviceName={phoneName}
          telemetry={telemetry}
          audioEnabled={desktopSettings.audio}
          actionMessage={actionMessage}
          pendingAction={pendingQuickAction}
          connectionActionPending={connectionActionPending}
          onConnectionToggle={(enabled) => void setConnectionEnabled(enabled)}
          onRestart={() => void restartConnection()}
          onAction={(action) => void runQuickAction(action)}
        />
        {desktopSettings.notificationsSync && <section className={styles.notifications}><RecentNotifications styles={styles} notifications={notifications} connected={connected} onError={setError} onRemove={(id) => setNotifications((current) => current.filter((item) => item.id !== id))} onClear={() => setNotifications([])} /></section>}
      </aside>
      <main className={styles.workspace}>
        <nav className={styles.tabs} aria-label="Echo sections">
          {tabs.map((tab) => { const Icon = tab.icon; return <button key={tab.id} className={`${styles.tab} ${view === tab.id ? styles.tabActive : ""}`} onClick={() => setView(tab.id)} onContextMenu={(event) => openContextMenu(event, [{ label: `Go to ${tab.label}`, onSelect: () => setView(tab.id) }])} aria-current={view === tab.id ? "page" : undefined}><Icon />{tab.label}</button>; })}
        </nav>
        <div className={`${styles.content} content-shell${view === "settings" ? " settings-content-shell" : ""}`}>
          {loading ? <div className="loading"><Spinner label="Starting Echo" /></div> : renderView(view, styles, status, events, connected, deviceId, setView, clipboardSync, setClipboardSyncState, setConnectionEnabled, connectDevice, pairingQr, telemetry, telemetryUpdatedAt, phoneName, desktopSettings, updateSettings, clearActivityEvent, clearRecentActivity)}
        </div>
      </main>
      {pairing && <div className="about-document-overlay pairing-overlay" role="presentation"><section className="about-document-dialog pairing-dialog" role="dialog" aria-modal="true" aria-labelledby="pairing-title" aria-describedby="pairing-description" onKeyDown={handlePairingKeyDown}><header><span aria-hidden="true"><Shield /></span><h3 id="pairing-title">Confirm this device</h3><button type="button" aria-label="Reject pairing" disabled={pairingAction !== null} onContextMenu={(event) => openContextMenu(event, [{ label: "Reject pairing", onSelect: () => void pair("reject_pairing"), disabled: pairingAction !== null }])} onClick={() => void pair("reject_pairing")}><X /></button></header><div className="about-document-body pairing-dialog-body"><p id="pairing-description">Compare this six-digit code with the code on Echo Phone. Only confirm when both codes match.</p><div className="pairing-code" aria-label={`Pairing code ${pairing.pairing_code ?? ""}`} onContextMenu={(event) => openContextMenu(event, [{ label: "Copy pairing code", onSelect: () => void navigator.clipboard?.writeText(pairing.pairing_code ?? "") }])}>{pairing.pairing_code}</div><p className="pairing-fingerprint" onContextMenu={(event) => openContextMenu(event, [{ label: "Copy fingerprint", onSelect: () => void navigator.clipboard?.writeText(pairing.fingerprint ?? "") }])}>Peer fingerprint: <code>{pairing.fingerprint}</code></p></div><footer className="pairing-actions"><Button ref={rejectPairingRef} className="pairing-reject" appearance="secondary" disabled={pairingAction !== null} onContextMenu={(event) => openContextMenu(event, [{ label: "Reject pairing", onSelect: () => void pair("reject_pairing"), disabled: pairingAction !== null }])} onClick={() => void pair("reject_pairing")}>{pairingAction === "reject_pairing" ? "Rejecting…" : "Reject"}</Button><Button ref={confirmPairingRef} appearance="primary" autoFocus disabled={pairingAction !== null} onContextMenu={(event) => openContextMenu(event, [{ label: "Confirm pairing", onSelect: () => void pair("confirm_pairing"), disabled: pairingAction !== null }])} onClick={() => void pair("confirm_pairing")}>{pairingAction === "confirm_pairing" ? "Confirming…" : "Confirm"}</Button></footer></section></div>}
      {error && <ErrorDialog message={error} onClose={() => setError(null)} />}
      <ContextMenu menu={contextMenu} onClose={closeContextMenu} />
    </FluentProvider>
    </ContextMenuContext.Provider>
  );
}

function DeviceStatusCard({ styles, connected, connectionState, deviceName, telemetry, audioEnabled, actionMessage, pendingAction, connectionActionPending, onConnectionToggle, onRestart, onAction }: {
  styles: ReturnType<typeof useStyles>;
  connected: boolean;
  connectionState: ConnectionPresentationState;
  deviceName: string;
  telemetry: DeviceTelemetry | null;
  audioEnabled: boolean;
  actionMessage: string | null;
  pendingAction: QuickAction | null;
  connectionActionPending: "toggle" | "restart" | null;
  onConnectionToggle: (enabled: boolean) => void;
  onRestart: () => void;
  onAction: (action: QuickAction) => void;
}) {
  const { open: openContextMenu } = useContextMenu();
  const soundSelected = telemetry?.sound_profile !== undefined && telemetry.sound_profile !== "normal";
  const batteryLevel = Math.max(0, Math.min(100, telemetry?.battery_level ?? 0));
  const shownDeviceName = connectionState === "disconnected" ? "No device connected" : deviceName;
  const deviceInitials = initialsForDevice(shownDeviceName);
  const toggleEnabled = connectionState !== "disconnected";
  const showRestart = connectionState === "discovering" || connectionState === "connecting";
  const statusLabel = connectionState === "connected" ? "Connected" : connectionState === "discovering" ? "Discovering…" : connectionState === "connecting" ? "Connecting…" : "Disconnected";
  const quickActionsEnabled = connected && connectionState === "connected";
  return <div className={`${styles.device} device-status-card connection-${connectionState}`} onContextMenu={(event) => {
    if ((event.target as HTMLElement | null)?.closest("button")) return;
    openContextMenu(event, [{ label: "Copy device name", onSelect: () => void navigator.clipboard?.writeText(shownDeviceName) }, { label: "Open device settings", onSelect: () => window.dispatchEvent(new CustomEvent("echo:navigate", { detail: "settings" })) }, { label: toggleEnabled ? "Disconnect Echo Phone" : "Connect Echo Phone", onSelect: () => onConnectionToggle(!toggleEnabled), disabled: connectionActionPending !== null }]);
  }}>
      <div className={styles.deviceHeader}>
        <div className="device-phone" aria-hidden="true"><span>{deviceInitials}</span></div>
        <div className="device-status-copy">
          <div className="device-name-row">
            <Text className={`${styles.deviceName} device-title`} title={shownDeviceName}>{shownDeviceName}</Text>
            <div className={`connection-pill connection-${connectionState}`}>{showRestart && <button type="button" className={`connection-reload ${connectionActionPending === "restart" ? "is-busy" : ""}`} aria-label={connectionState === "connecting" ? "Retry connection" : "Restart discovery"} title={connectionState === "connecting" ? "Retry connection" : "Restart discovery"} disabled={connectionActionPending !== null} onContextMenu={(event) => openContextMenu(event, [{ label: connectionState === "connecting" ? "Retry connection" : "Restart discovery", onSelect: onRestart, disabled: connectionActionPending !== null }])} onClick={onRestart}><ArrowSync20Regular /></button>}<span className="status-dot" /><span>{statusLabel}</span><button type="button" className={`connection-switch ${toggleEnabled ? "is-connected" : ""}`} role="switch" aria-checked={toggleEnabled} aria-label={toggleEnabled ? "Disconnect Echo Phone" : "Connect Echo Phone"} title={toggleEnabled ? "Disconnect Echo Phone" : "Connect Echo Phone"} disabled={connectionActionPending !== null} onContextMenu={(event) => openContextMenu(event, [{ label: toggleEnabled ? "Disconnect Echo Phone" : "Connect Echo Phone", onSelect: () => onConnectionToggle(!toggleEnabled), disabled: connectionActionPending !== null }])} onClick={() => onConnectionToggle(!toggleEnabled)}><span /></button></div>
          </div>
          <div className="telemetry-row">
          <Bluetooth20Regular title={telemetry?.bluetooth_enabled ? "Bluetooth enabled" : "Bluetooth off or unavailable"} className={telemetry?.bluetooth_enabled ? "telemetry-active" : "telemetry-muted"} />
          <Wifi124Regular title={telemetry?.wifi_connected ? "Wi-Fi connected" : "Wi-Fi disconnected"} className={telemetry?.wifi_connected ? "telemetry-active" : "telemetry-muted"} />
          <span className={`battery-status ${telemetry?.is_charging ? "charging" : ""}`} title={telemetry ? `${telemetry.battery_level}%${telemetry.is_charging ? ", charging" : ""}` : "Battery unavailable"}><span className="battery-meter" role="img" aria-label={telemetry ? `Battery ${telemetry.battery_level}%${telemetry.is_charging ? ", charging" : ""}` : "Battery unavailable"}><i style={{ width: `${batteryLevel}%` }} />{telemetry?.is_charging && <Zap className="battery-charge-indicator" aria-hidden="true" />}</span><small>{telemetry ? `${telemetry.battery_level}%` : "--"}</small></span>
        </div>
        </div>
      </div>
    <div className="sim-signals">
      {telemetry?.sim_signals.map((sim) => <span key={sim.subscription_id} className="sim-signal" title={`SIM ${sim.slot_index + 1}: ${sim.carrier_name || "Unknown carrier"}, signal ${sim.signal_level} of 4`}><CellularData124Regular style={{ opacity: Math.max(.25, sim.signal_level / 4) }} /><small>{sim.carrier_name || `SIM ${sim.slot_index + 1}`}</small></span>)}
      {telemetry && telemetry.sim_signals.length === 0 && <span className="sim-signal telemetry-muted"><CellularData124Regular /><small>No SIM signal</small></span>}
    </div>
    <div className="quick-actions">
      <Button appearance="subtle" className={telemetry?.do_not_disturb_enabled ? "quick-action-selected" : undefined} icon={<svg xmlns="http://www.w3.org/2000/svg" width="20" height="20" viewBox="0 -960 960 960" fill="currentColor" aria-hidden="true"><path d="M280-440h400v-80H280v80Zm200 360q-83 0-156-31.5T197-197q-54-54-85.5-127T80-480q0-83 31.5-156T197-763q54-54 127-85.5T480-880q83 0 156 31.5T763-763q54 54 85.5 127T880-480q0 83-31.5 156T763-197q-54 54-127 85.5T480-80Zm0-80q134 0 227-93t93-227q0-134-93-227t-227-93q-134 0-227 93t-93 227q0 134 93 227t227 93Zm0-320Z" /></svg>} aria-label="Toggle Do Not Disturb" aria-pressed={telemetry?.do_not_disturb_enabled ?? false} title={telemetry?.do_not_disturb_enabled ? "Do Not Disturb is enabled" : "Do Not Disturb is disabled"} disabled={!quickActionsEnabled || pendingAction !== null} onContextMenu={(event) => openContextMenu(event, [{ label: telemetry?.do_not_disturb_enabled ? "Disable Do Not Disturb" : "Enable Do Not Disturb", onSelect: () => onAction("toggle_do_not_disturb"), disabled: !quickActionsEnabled || pendingAction !== null }])} onClick={() => onAction("toggle_do_not_disturb")} />
      <Button appearance="subtle" className={soundSelected ? "quick-action-selected" : undefined} icon={<Speaker220Regular />} aria-label="Cycle sound profile" aria-pressed={soundSelected} title={`Sound profile: ${telemetry?.sound_profile ?? "unknown"}`} disabled={!quickActionsEnabled || pendingAction !== null} onContextMenu={(event) => openContextMenu(event, [{ label: "Cycle sound profile", onSelect: () => onAction("cycle_sound_profile"), disabled: !quickActionsEnabled || pendingAction !== null }, { label: `Current: ${telemetry?.sound_profile ?? "unknown"}`, onSelect: () => undefined, disabled: true }])} onClick={() => onAction("cycle_sound_profile")} />
      <Button appearance="subtle" className={telemetry?.media_playing ? "quick-action-selected" : undefined} icon={<MusicNote220Regular />} aria-label="Play or pause phone media" aria-pressed={telemetry?.media_playing ?? false} title={audioEnabled ? telemetry?.media_playing ? "Phone media is playing" : "Phone media is paused" : "Audio & Media Player is disabled in Settings"} disabled={!quickActionsEnabled || !audioEnabled || pendingAction !== null} onContextMenu={(event) => openContextMenu(event, [{ label: telemetry?.media_playing ? "Pause phone media" : "Play phone media", onSelect: () => onAction("toggle_media_controls"), disabled: !quickActionsEnabled || !audioEnabled || pendingAction !== null }])} onClick={() => onAction("toggle_media_controls")} />
      <Button appearance="subtle" className={telemetry?.find_phone_active ? "quick-action-selected" : undefined} icon={<Phone20Regular />} aria-label="Find my phone" aria-pressed={telemetry?.find_phone_active ?? false} title={telemetry?.find_phone_active ? "Find My Phone is ringing" : "Find My Phone is inactive"} disabled={!quickActionsEnabled || pendingAction !== null} onContextMenu={(event) => openContextMenu(event, [{ label: telemetry?.find_phone_active ? "Stop ringing phone" : "Ring my phone", onSelect: () => onAction("find_my_phone"), disabled: !quickActionsEnabled || pendingAction !== null }])} onClick={() => onAction("find_my_phone")} />
    </div>
    {(pendingAction || actionMessage) && <Caption1 className="quick-action-result" role="status">{pendingAction ? "Sending command to Echo Phone…" : actionMessage}</Caption1>}
  </div>;
}

function initialsForDevice(deviceName: string) {
  const initials = deviceName.trim().split(/\s+/).filter(Boolean).map((part) => part[0]).join("").slice(0, 2).toUpperCase();
  return initials || "EP";
}

function renderView(view: View, styles: ReturnType<typeof useStyles>, status: Status | null, events: EchoEvent[], connected: boolean, deviceId: string, setView: (view: View) => void, clipboardSync: boolean, setClipboardSync: (enabled: boolean) => void, setConnectionEnabled: (enabled: boolean) => Promise<void>, connectDevice: (deviceId: string) => Promise<void>, pairingQr: PairingQr | null, telemetry: DeviceTelemetry | null, telemetryUpdatedAt: number | null, phoneName: string, desktopSettings: DesktopSettings, updateSettings: (patch: Partial<DesktopSettings>) => Promise<void>, clearActivityEvent: (event: EchoEvent) => void, clearRecentActivity: () => void) {
  if (view === "files") return desktopSettings.files ? <FilesView styles={styles} connected={connected} events={events} /> : <FeatureDisabledView styles={styles} title="File Access & Transfers" />;
  if (view === "messages") return desktopSettings.messages ? <MessagesView styles={styles} connected={connected} /> : <FeatureDisabledView styles={styles} title="Messages" />;
  if (view === "calls") return desktopSettings.calls ? <CallsView styles={styles} connected={connected} phoneName={phoneName} /> : <FeatureDisabledView styles={styles} title="Call History" />;
  if (view === "settings") return <SettingsView styles={styles} status={status} events={events} connected={connected} phoneName={phoneName} telemetry={telemetry} telemetryUpdatedAt={telemetryUpdatedAt} clipboardSync={clipboardSync} setClipboardSync={setClipboardSync} onDisconnect={() => setConnectionEnabled(false)} onConnect={connectDevice} pairingQr={pairingQr} desktopSettings={desktopSettings} updateSettings={updateSettings} />;
  return <OverviewView styles={styles} events={events} connected={connected} deviceId={deviceId} telemetry={telemetry} onOpenFiles={() => setView("files")} onClearActivityEvent={clearActivityEvent} onClearRecentActivity={clearRecentActivity} />;
}

function FeatureDisabledView({ styles, title }: { styles: ReturnType<typeof useStyles>; title: string }) {
  return <div className="tab-scroll"><section className={styles.panel}><h2 className={styles.panelTitle}>{title}</h2><Text className={styles.muted}>This feature is disabled. Re-enable it in Settings to use it again.</Text></section></div>;
}

function PairingQrCard({ qr }: { qr: PairingQr | null }) {
  return <section className="pairing-qr-card">
    <div className="pairing-qr-copy">
      <Text weight="semibold">Pair a new Android phone</Text>
      <Caption1>On Echo Android, choose Add New PC → Scan QR, then scan this code. The fingerprint targets this desktop and the normal six-digit confirmation still protects the connection.</Caption1>
      {qr ? <Caption1 className="fingerprint">Desktop fingerprint: {qr.fingerprint}</Caption1> : <Caption1>Preparing pairing code…</Caption1>}
    </div>
    {qr ? <img className="pairing-qr-image" src={`data:image/svg+xml;charset=utf-8,${encodeURIComponent(qr.svg)}`} alt="Echo Desktop pairing QR code" /> : <div className="pairing-qr-loading"><Spinner label="Preparing QR code" /></div>}
  </section>;
}

function PairingQrDialog({ qr, onClose }: { qr: PairingQr | null; onClose: () => void }) {
  const { open: openContextMenu } = useContextMenu();
  const [pairingMethod, setPairingMethod] = useState<"choose" | "qr" | "discovery">("choose");
  const qrImage = qr ? `data:image/svg+xml;charset=utf-8,${encodeURIComponent(qr.svg)}` : null;
  return <div className="settings-qr-overlay" role="presentation" onMouseDown={onClose}>
    <section className="settings-qr-popover" role="dialog" aria-modal="true" aria-labelledby="pair-device-title" onMouseDown={(event) => event.stopPropagation()}>
      <div className="settings-qr-header"><span className="settings-qr-phone-icon"><Smartphone /></span><h3 id="pair-device-title">Pair new device</h3><button type="button" className="settings-qr-close" aria-label="Close QR pairing" onContextMenu={(event) => openContextMenu(event, [{ label: "Close pairing", onSelect: onClose }])} onClick={onClose}><X /></button></div>
      {pairingMethod === "choose" ? <>
        <div className="settings-qr-body settings-pairing-chooser">
          <p className="settings-pairing-intro">Choose how you want to connect your phone to Echo Desktop.</p>
          <button type="button" className="settings-pairing-option" onContextMenu={(event) => openContextMenu(event, [{ label: "Scan nearby devices", onSelect: () => setPairingMethod("discovery") }])} onClick={() => setPairingMethod("discovery")}>
            <span className="settings-pairing-option-icon"><Wifi /></span>
            <span><strong>Scan nearby devices</strong><small>Find this desktop over your local Wi-Fi network.</small></span>
            <ChevronRight />
          </button>
          <button type="button" className="settings-pairing-option" onContextMenu={(event) => openContextMenu(event, [{ label: "Scan a QR code", onSelect: () => setPairingMethod("qr") }])} onClick={() => setPairingMethod("qr")}>
            <span className="settings-pairing-option-icon"><QrCode /></span>
            <span><strong>Scan a QR code</strong><small>Point Echo Android at this desktop’s pairing code.</small></span>
            <ChevronRight />
          </button>
        </div>
        <footer className="settings-qr-footer settings-pairing-chooser-footer"><span /> <Button appearance="subtle" size="small" onContextMenu={(event) => openContextMenu(event, [{ label: "Cancel", onSelect: onClose }])} onClick={onClose}>Cancel</Button></footer>
      </> : pairingMethod === "qr" ? <>
        <div className="settings-qr-body">
          <div className="settings-qr-steps"><span>1. Open Echo</span><i>•</i><span>2. Scan QR</span></div>
          <div className="settings-qr-code-wrap">{qrImage ? <img className="settings-qr-code" src={qrImage} alt="Echo Desktop pairing QR code" /> : <div className="settings-qr-loading"><Spinner label="Preparing QR code" /></div>}<span className="settings-qr-centre-mark"><ChevronRight /></span></div>
          <div className="settings-qr-ready"><span /><strong>Ready to pair</strong></div>
        </div>
        <footer className="settings-qr-footer"><button type="button" className="settings-qr-use-code" onContextMenu={(event) => openContextMenu(event, [{ label: "Use nearby discovery", onSelect: () => setPairingMethod("discovery") }])} onClick={() => setPairingMethod("discovery")}>Use nearby discovery <span>→</span></button><Button appearance="subtle" size="small" onContextMenu={(event) => openContextMenu(event, [{ label: "Cancel", onSelect: onClose }])} onClick={onClose}>Cancel</Button></footer>
      </> : <>
        <div className="settings-qr-body settings-discovery-body">
          <div className="settings-discovery-icon"><Wifi /></div>
          <h4>Scan for nearby devices</h4>
          <p>On Echo Android, choose <strong>Add New PC</strong>, then select <strong>Scan Network</strong>. Keep both devices on the same Wi-Fi network.</p>
          <div className="settings-qr-ready"><span /><strong>Waiting for a pairing request</strong></div>
          <small>When the phone is found, Echo will show the same six-digit security check before trusting it.</small>
        </div>
        <footer className="settings-qr-footer"><button type="button" className="settings-qr-use-code" onContextMenu={(event) => openContextMenu(event, [{ label: "Use QR code", onSelect: () => setPairingMethod("qr") }])} onClick={() => setPairingMethod("qr")}>Use QR code <span>→</span></button><Button appearance="subtle" size="small" onContextMenu={(event) => openContextMenu(event, [{ label: "Cancel", onSelect: onClose }])} onClick={onClose}>Cancel</Button></footer>
      </>}
    </section>
  </div>;
}

function AboutDocumentDialog({ document, onClose }: { document: AboutDocument; onClose: () => void }) {
  const { open: openContextMenu } = useContextMenu();
  const [noticeError, setNoticeError] = useState<string | null>(null);
  const copy: Record<AboutDocument, { title: string; Icon: typeof Feather; body: ReactNode }> = {
    licence: { title: "Echo Software Licence Terms", Icon: Feather, body: aboutDocumentBodies.licence },
    services: { title: "Services Agreement", Icon: FileText, body: aboutDocumentBodies.services },
    privacy: { title: "Privacy Statement", Icon: Shield, body: aboutDocumentBodies.privacy },
    notices: { title: "Third-Party Notices & Open Source", Icon: Package, body: aboutDocumentBodies.notices },
    release_notes: { title: "Echo 0.1.0 Release Notes", Icon: Package, body: <ReleaseNotesContent /> },
  };
  const { title, Icon, body } = copy[document];
  const releaseNotes = document === "release_notes";
  const openFullNotices = async () => {
    try {
      await invoke("open_third_party_notices");
      setNoticeError(null);
    } catch (reason) {
      setNoticeError(String(reason));
    }
  };
  return <div className="about-document-overlay" role="presentation" onMouseDown={onClose}><section className={`about-document-dialog${releaseNotes ? " release-notes-dialog" : " legal-document-dialog"}`} role="dialog" aria-modal="true" aria-labelledby="about-document-title" onMouseDown={(event) => event.stopPropagation()}><header><span><Icon /></span><h3 id="about-document-title">{title}</h3><button type="button" aria-label="Close" onContextMenu={(event) => openContextMenu(event, [{ label: "Close document", onSelect: onClose }])} onClick={onClose}><X /></button></header><div className={`about-document-body${releaseNotes ? " release-notes-body" : " legal-document-body"}`} onContextMenu={(event) => openContextMenu(event, [{ label: "Copy document text", onSelect: () => void navigator.clipboard?.writeText((event.currentTarget as HTMLElement).innerText) }])}>{body}</div><footer>{document === "notices" && <div className="about-document-footer-action"><Button appearance="secondary" size="small" onContextMenu={(event) => openContextMenu(event, [{ label: "Open full notices", onSelect: () => void openFullNotices() }])} onClick={() => void openFullNotices()}>Open full notices</Button>{noticeError && <span className="about-document-action-error" role="alert">{noticeError}</span>}</div>}<Button appearance="primary" size="small" onContextMenu={(event) => openContextMenu(event, [{ label: "Done", onSelect: onClose }])} onClick={onClose}>Done</Button></footer></section></div>;
}

function TroubleshootingGuideDialog({ guide, onClose }: { guide: TroubleshootingGuide; onClose: () => void }) {
  const { open: openContextMenu } = useContextMenu();
  const GuideIcon = guide.Icon;
  return <div className="about-document-overlay" role="presentation" onMouseDown={onClose}><section className="about-document-dialog troubleshooting-guide-dialog" role="dialog" aria-modal="true" aria-labelledby="troubleshooting-guide-title" onMouseDown={(event) => event.stopPropagation()}><header><span><GuideIcon /></span><div className="troubleshooting-guide-heading"><h3 id="troubleshooting-guide-title">{guide.title}</h3><em className="guide-tag">{guide.tag}</em></div><button type="button" aria-label="Close" onContextMenu={(event) => openContextMenu(event, [{ label: "Close guide", onSelect: onClose }])} onClick={onClose}><X /></button></header><div className="about-document-body troubleshooting-guide-body" onContextMenu={(event) => openContextMenu(event, [{ label: "Copy guide text", onSelect: () => void navigator.clipboard?.writeText((event.currentTarget as HTMLElement).innerText) }])}><p className="troubleshooting-guide-intro">{guide.intro}</p>{guide.sections.map((section, index) => <section className="troubleshooting-guide-section" key={guide.id + "-" + index}><h4>{section.title}</h4>{section.body}</section>)}</div><footer><Button appearance="primary" size="small" onContextMenu={(event) => openContextMenu(event, [{ label: "Done", onSelect: onClose }])} onClick={onClose}>Done</Button></footer></section></div>;
}

type ReleaseNotesBlock =
  | { kind: "heading"; level: 1 | 2 | 3; text: string }
  | { kind: "paragraph"; text: string }
  | { kind: "list"; ordered: boolean; items: string[] }
  | { kind: "table"; headers: string[]; rows: string[][] }
  | { kind: "code"; text: string };

function ReleaseNotesContent() {
  return <div className="release-notes-markdown">{parseReleaseNotes(releaseNotesMarkdown).map((block, index) => {
    if (block.kind === "heading") {
      if (block.level === 1) return <h1 key={index}>{renderReleaseNotesInline(block.text)}</h1>;
      if (block.level === 2) return <h2 key={index}>{renderReleaseNotesInline(block.text)}</h2>;
      return <h3 key={index}>{renderReleaseNotesInline(block.text)}</h3>;
    }
    if (block.kind === "paragraph") return <p key={index}>{renderReleaseNotesInline(block.text)}</p>;
    if (block.kind === "list") {
      const List = block.ordered ? "ol" : "ul";
      return <List key={index}>{block.items.map((item, itemIndex) => <li key={itemIndex}>{renderReleaseNotesInline(item)}</li>)}</List>;
    }
    if (block.kind === "table") {
      return <table key={index}><thead><tr>{block.headers.map((header, headerIndex) => <th key={headerIndex}>{renderReleaseNotesInline(header)}</th>)}</tr></thead><tbody>{block.rows.map((row, rowIndex) => <tr key={rowIndex}>{row.map((cell, cellIndex) => <td key={cellIndex}>{renderReleaseNotesInline(cell)}</td>)}</tr>)}</tbody></table>;
    }
    return <pre key={index}><code>{block.text}</code></pre>;
  })}</div>;
}

function parseReleaseNotes(markdown: string): ReleaseNotesBlock[] {
  const lines = markdown.replace(/\r/g, "").split("\n");
  const blocks: ReleaseNotesBlock[] = [];
  let index = 0;
  while (index < lines.length) {
    const line = lines[index].trimEnd();
    if (!line.trim()) { index += 1; continue; }
    const fence = line.match(/^~~~(?:.*)?$/);
    if (fence) {
      index += 1;
      const code: string[] = [];
      while (index < lines.length && !/^~~~\s*$/.test(lines[index])) { code.push(lines[index]); index += 1; }
      if (index < lines.length) index += 1;
      blocks.push({ kind: "code", text: code.join("\n") });
      continue;
    }
    const heading = line.match(/^(#{1,3})\s+(.+)$/);
    if (heading) {
      blocks.push({ kind: "heading", level: heading[1].length as 1 | 2 | 3, text: heading[2] });
      index += 1;
      continue;
    }
    if (/^\|/.test(line)) {
      const tableLines: string[] = [];
      while (index < lines.length && /^\|/.test(lines[index].trim())) { tableLines.push(lines[index].trim()); index += 1; }
      const rows = tableLines.map(parseReleaseNotesTableRow);
      if (rows.length > 1) {
        const dataRows = rows.slice(1).filter((row) => !row.every((cell) => /^:?-{3,}:?$/.test(cell)));
        blocks.push({ kind: "table", headers: rows[0], rows: dataRows });
      }
      continue;
    }
    const listMatch = line.match(/^(-|\d+\.)\s+(.+)$/);
    if (listMatch) {
      const ordered = listMatch[1] !== "-";
      const items: string[] = [];
      while (index < lines.length) {
        const current = lines[index].trim();
        const item = current.match(ordered ? /^\d+\.\s+(.+)$/ : /^-\s+(.+)$/);
        if (!item) break;
        items.push(item[1]);
        index += 1;
        while (index < lines.length) {
          const continuation = lines[index].trimEnd();
          if (!continuation.trim() || /^(#{1,3})\s+/.test(continuation) || /^~~~/.test(continuation) || /^\|/.test(continuation) || /^(-|\d+\.)\s+/.test(continuation)) break;
          items[items.length - 1] += ` ${continuation.trim()}`;
          index += 1;
        }
      }
      blocks.push({ kind: "list", ordered, items });
      continue;
    }
    const paragraph: string[] = [line.trim()];
    index += 1;
    while (index < lines.length) {
      const next = lines[index].trimEnd();
      if (!next.trim() || /^(#{1,3})\s+/.test(next) || /^~~~/.test(next) || /^\|/.test(next) || /^(-|\d+\.)\s+/.test(next)) break;
      paragraph.push(next.trim());
      index += 1;
    }
    blocks.push({ kind: "paragraph", text: paragraph.join(" ") });
  }
  return blocks;
}

function parseReleaseNotesTableRow(line: string): string[] {
  return line.replace(/^\|/, "").replace(/\|$/, "").split("|").map((cell) => cell.trim());
}

function renderReleaseNotesInline(text: string): ReactNode[] {
  return text.split(/(\*\*[^*]+\*\*|`[^`]+`)/g).filter(Boolean).map((part, index) => {
    if (part.startsWith("**") && part.endsWith("**")) return <strong key={index}>{part.slice(2, -2)}</strong>;
    if (part.startsWith("`") && part.endsWith("`")) return <code key={index}>{part.slice(1, -1)}</code>;
    return <Fragment key={index}>{part}</Fragment>;
  });
}

function ErrorDialog({ message, onClose }: { message: string; onClose: () => void }) {
  const { open: openContextMenu } = useContextMenu();
  return <div className="about-document-overlay error-dialog-overlay" role="presentation" onMouseDown={onClose}><section className="about-document-dialog error-dialog" role="alertdialog" aria-modal="true" aria-labelledby="error-dialog-title" aria-describedby="error-dialog-message" onMouseDown={(event) => event.stopPropagation()} onKeyDown={(event) => { if (event.key === "Escape") onClose(); }}><header><span aria-hidden="true"><DismissCircle24Regular /></span><h3 id="error-dialog-title">Something went wrong</h3><button type="button" aria-label="Close error message" onContextMenu={(event) => openContextMenu(event, [{ label: "Close error", onSelect: onClose }])} onClick={onClose}><X /></button></header><div className="about-document-body"><p id="error-dialog-message" onContextMenu={(event) => openContextMenu(event, [{ label: "Copy error message", onSelect: () => void navigator.clipboard?.writeText(message) }])}>{message}</p></div><footer><Button appearance="primary" size="small" autoFocus onContextMenu={(event) => openContextMenu(event, [{ label: "Close error", onSelect: onClose }])} onClick={onClose}>Close</Button></footer></section></div>;
}

function MediaPreviewDialog({ preview, onClose }: { preview: MediaPreview; onClose: () => void }) {
  const { open: openContextMenu } = useContextMenu();
  const name = preview.path.split("/").filter(Boolean).at(-1) ?? "Media preview";
  const isVideo = /\.(?:3gp|avi|m4v|mkv|mov|mp4|mpeg|mpg|webm)$/i.test(name);
  return <div className="about-document-overlay media-preview-overlay" role="presentation" onMouseDown={onClose}><section className="about-document-dialog media-preview-dialog" role="dialog" aria-modal="true" aria-labelledby="media-preview-title" onMouseDown={(event) => event.stopPropagation()} onKeyDown={(event) => { if (event.key === "Escape") onClose(); }}><header><span aria-hidden="true"><FileText /></span><h3 id="media-preview-title" title={name}>{name}</h3><button type="button" aria-label="Close preview" onContextMenu={(event) => openContextMenu(event, [{ label: "Close preview", onSelect: onClose }])} onClick={onClose}><X /></button></header><div className="about-document-body media-preview-body"><img className="media-preview-image" src={preview.src} alt={isVideo ? `Video thumbnail for ${name}` : `Preview of ${name}`} onContextMenu={(event) => openContextMenu(event, [{ label: "Copy file path", onSelect: () => void navigator.clipboard?.writeText(preview.path) }, { label: "Close preview", onSelect: onClose }])} />{isVideo && <p className="media-preview-caption">Video thumbnail</p>}</div><footer><Button appearance="primary" size="small" autoFocus onContextMenu={(event) => openContextMenu(event, [{ label: "Done", onSelect: onClose }])} onClick={onClose}>Done</Button></footer></section></div>;
}

function FeedbackDialog({ status, events, connected, phoneName, telemetry, clipboardSync, desktopSettings, appVersion, onClose }: { status: Status | null; events: EchoEvent[]; connected: boolean; phoneName: string; telemetry: DeviceTelemetry | null; clipboardSync: boolean; desktopSettings: DesktopSettings; appVersion: string | null; onClose: () => void }) {
  const { open: openContextMenu } = useContextMenu();
  const [category, setCategory] = useState("General");
  const [summary, setSummary] = useState("");
  const [description, setDescription] = useState("");
  const [steps, setSteps] = useState("");
  const [includeDiagnostics, setIncludeDiagnostics] = useState(true);
  const [preparingReport, setPreparingReport] = useState(false);
  const diagnostics = [
    "Echo Desktop diagnostic snapshot",
    `App version: ${appVersion ? `v${appVersion}` : "unknown"}`,
    `Connection: ${status?.state ?? (connected ? "connected" : "disconnected")}`,
    `Connected device: ${phoneName || "none"}`,
    `Wi-Fi: ${telemetry ? telemetry.wifi_connected ? "connected" : "disconnected" : "unavailable"}`,
    `Bluetooth: ${telemetry ? telemetry.bluetooth_enabled ? "enabled" : "disabled or unavailable" : "unavailable"}`,
    `Battery: ${telemetry ? `${telemetry.battery_level}%${telemetry.is_charging ? ", charging" : ""}` : "unavailable"}`,
    `Features: notifications=${desktopSettings.notificationsSync}, messages=${desktopSettings.messages}, calls=${desktopSettings.calls}, files=${desktopSettings.files}, audio=${desktopSettings.audio}, clipboard=${clipboardSync}`,
    "Recent event kinds:",
    ...(events.slice(-12).map((event) => `- ${event.kind}${event.state ? ` (${event.state})` : ""}`)),
  ].join("\n");
  async function openEmail() {
    setPreparingReport(true);
    const subject = `[Echo] ${category}: ${summary.trim() || "Desktop feedback"}`;
    let reportPath: string | null = null;
    try {
      const report = await invoke<FeedbackReportPayload>("prepare_feedback_report", {
        input: {
          category,
          summary,
          description,
          steps,
          diagnostics: includeDiagnostics ? diagnostics : "",
          include_diagnostics: includeDiagnostics,
        },
      });
      reportPath = report.path;
    } catch {
      // Still open the email if report creation fails; the feedback text remains useful.
    }
    const body = [
      "Echo Desktop feedback",
      "",
      `Category: ${category}`,
      `Summary: ${summary.trim() || "(not provided)"}`,
      "",
      "Description:",
      description.trim() || "(not provided)",
      "",
      "Steps to reproduce:",
      steps.trim() || "(not provided)",
      "",
      includeDiagnostics ? diagnostics : "Diagnostics were not included.",
      reportPath ? `\nSupport bundle (attach this file): ${reportPath}` : "\nSupport bundle could not be prepared automatically.",
      "",
      "Privacy note: this email contains no SMS, call, notification, clipboard, trust-key, QR, or file contents.",
    ].join("\n");
    const mailto = `mailto:${feedbackRecipient}?subject=${encodeURIComponent(subject)}&body=${encodeURIComponent(body)}`;
    window.location.href = mailto;
    setPreparingReport(false);
    onClose();
  }
  return <div className="about-document-overlay feedback-dialog-overlay" role="presentation" onMouseDown={onClose}><section className="about-document-dialog feedback-dialog" role="dialog" aria-modal="true" aria-labelledby="feedback-dialog-title" onMouseDown={(event) => event.stopPropagation()} onKeyDown={(event) => { if (event.key === "Escape") onClose(); }}><header><span><MessageSquarePlus /></span><h3 id="feedback-dialog-title">Send Feedback &amp; Diagnostics</h3><button type="button" aria-label="Close feedback" onContextMenu={(event) => openContextMenu(event, [{ label: "Close feedback", onSelect: onClose }])} onClick={onClose}><X /></button></header><div className="feedback-dialog-body"><label><span>Category</span><select value={category} onChange={(event) => setCategory(event.target.value)}><option>General</option><option>Connection</option><option>Files</option><option>Messages</option><option>Calls</option><option>Notifications</option><option>User interface</option></select></label><label><span>Short summary</span><input value={summary} onChange={(event) => setSummary(event.target.value)} placeholder="What went wrong?" autoFocus /></label><label><span>Description</span><textarea value={description} onChange={(event) => setDescription(event.target.value)} placeholder="Tell us what you expected and what happened." rows={4} /></label><label><span>Steps to reproduce</span><textarea value={steps} onChange={(event) => setSteps(event.target.value)} placeholder="1. Open… 2. Click… 3. Observe…" rows={3} /></label><label className="feedback-diagnostics-toggle"><input type="checkbox" checked={includeDiagnostics} onChange={(event) => setIncludeDiagnostics(event.target.checked)} /><span><strong>Include privacy-safe diagnostics</strong><small>Connection state, app settings, device telemetry, recent event types, and sanitized recent logs.</small></span></label><p className="feedback-email-note">Your default email app will open with this report. {feedbackRecipient ? `It will be addressed to ${feedbackRecipient}.` : "Add the support address in your email app before sending."}</p></div><footer><Button appearance="subtle" size="small" onContextMenu={(event) => openContextMenu(event, [{ label: "Cancel", onSelect: onClose }])} onClick={onClose}>Cancel</Button><Button appearance="primary" size="small" icon={<LucideSend />} disabled={preparingReport} onContextMenu={(event) => openContextMenu(event, [{ label: preparingReport ? "Preparing support bundle" : "Open email composer", onSelect: openEmail, disabled: preparingReport }])} onClick={() => void openEmail()}>{preparingReport ? "Preparing…" : "Open email"}</Button></footer></section></div>;
}

function OverviewView({ styles, events, connected, deviceId, telemetry, onOpenFiles, onClearActivityEvent, onClearRecentActivity }: { styles: ReturnType<typeof useStyles>; events: EchoEvent[]; connected: boolean; deviceId: string; telemetry: DeviceTelemetry | null; onOpenFiles: () => void; onClearActivityEvent: (event: EchoEvent) => void; onClearRecentActivity: () => void }) {
  const { open: openContextMenu } = useContextMenu();
  const hasRecentActivity = events.some(isRecentActivityEvent);
  const mediaSummary = !connected
    ? "Connect Echo Phone to see its current media state."
    : telemetry?.media_playing
      ? "Media is currently playing on Echo Phone. Use the media control in the device panel to pause it."
      : "No media is playing on Echo Phone.";
  return <div className="tab-scroll"><section className={styles.hero}><div className="connection-illustration" aria-hidden="true"><div className="monitor"><div /></div><div className="connection-dots"><i /><i /><i /></div><div className="phone"><span /><b /></div></div><h2 className={styles.heroTitle}>{connected ? "Echo Phone is connected" : "Waiting for Echo Phone"}</h2><Text className={styles.heroText}>{connected ? "Your phone is ready. Open files, check messages, or see recent activity from your device." : "Keep Echo open while the connection is being established."}</Text><Button icon={<FolderOpen24Regular />} className={styles.primaryAction} onContextMenu={(event) => openContextMenu(event, [{ label: "Open files", onSelect: onOpenFiles }])} onClick={onOpenFiles}>Open files</Button></section><div className="overview-device"><div className="device-footer"><span>Device {deviceId}</span><span>{telemetry?.wifi_connected ? "Wi-Fi connected" : "Network status unavailable"}</span></div></div><section className={styles.section}><div className="activity-section-heading"><h3 className={styles.sectionTitle}>Recent activity</h3><Button appearance="subtle" size="small" disabled={!hasRecentActivity} onContextMenu={(event) => openContextMenu(event, [{ label: "Clear recent activity", onSelect: onClearRecentActivity, disabled: !hasRecentActivity }])} onClick={onClearRecentActivity}>Clear all</Button></div><ActivityList styles={styles} events={events} onClearEvent={onClearActivityEvent} /></section><section className={styles.section}><h3 className={styles.sectionTitle}>Now playing</h3><Text className={styles.muted}>{mediaSummary}</Text></section></div>;
}

type RemotePath = string & { readonly __remotePath: unique symbol };
const REMOTE_STORAGE_ROOT = "/storage/emulated/0" as RemotePath;

function normalizeRemotePath(input: string): RemotePath | null {
  const segments = input.replaceAll("\\", "/").split("/").filter(Boolean);
  const rootSegments = REMOTE_STORAGE_ROOT.split("/").filter(Boolean);
  if (rootSegments.some((segment, index) => segments[index] !== segment)) return null;
  const childSegments = segments.slice(rootSegments.length);
  if (childSegments.some((segment) => segment === "." || segment === "..")) return null;
  return `${REMOTE_STORAGE_ROOT}${childSegments.length ? `/${childSegments.join("/")}` : ""}` as RemotePath;
}

function parentRemotePath(path: RemotePath): RemotePath {
  if (path === REMOTE_STORAGE_ROOT) return REMOTE_STORAGE_ROOT;
  const parent = path.split("/").slice(0, -1).join("/");
  return normalizeRemotePath(parent) ?? REMOTE_STORAGE_ROOT;
}

function childRemotePath(parent: RemotePath, name: string): RemotePath | null {
  if (!name || name === "." || name === ".." || name.includes("/") || name.includes("\\")) return null;
  return normalizeRemotePath(`${parent}/${name}`);
}

function FilesView({ styles, connected, events }: { styles: ReturnType<typeof useStyles>; connected: boolean; events: EchoEvent[] }) {
  const { open: openContextMenu } = useContextMenu();
  const [currentPath, setCurrentPath] = useState<RemotePath>(REMOTE_STORAGE_ROOT);
  const [pathInput, setPathInput] = useState<string>(REMOTE_STORAGE_ROOT);
  const [pendingPath, setPendingPath] = useState<RemotePath | null>(null);
  const [pendingThumbnail, setPendingThumbnail] = useState<RemotePath | null>(null);
  const [entries, setEntries] = useState<DirectoryEntry[]>([]);
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<string | null>(null);
  const [thumbnail, setThumbnail] = useState<MediaPreview | null>(null);
  const [transfer, setTransfer] = useState<{ id?: string; name?: string; done: number; total: number; paused: boolean; startedAt: number; sampleAt: number; sampleBytes: number; bytesPerSecond?: number } | null>(null);
  const activeTransferId = useRef<string | null>(null);
  const canceledTransferIds = useRef<Set<string>>(new Set());
  const [pushBusy, setPushBusy] = useState(false);
  const [dropActive, setDropActive] = useState(false);
  const [selectedPaths, setSelectedPaths] = useState<Set<RemotePath>>(() => new Set());
  const [selectionMode, setSelectionMode] = useState(false);
  const [downloadQueueCount, setDownloadQueueCount] = useState(0);
  const downloadQueue = useRef<RemotePath[]>([]);
  const downloadInFlight = useRef(false);
  const downloadCompleted = useRef(0);
  const downloadFailed = useRef(0);

  async function list(target: RemotePath) {
    if (!connected) {
      setMessage("Connect Echo Phone to browse files.");
      return;
    }
    setBusy(true);
    setMessage(null);
    setThumbnail(null);
    setPendingThumbnail(null);
    setSelectedPaths(new Set());
    setSelectionMode(false);
    setPendingPath(target);
    try {
      await invoke("request_directory", { path: target });
    } catch (reason) {
      setMessage(String(reason));
      setPendingPath(null);
      setBusy(false);
    } finally {
      // The visible path and loading state are committed by the matching listing event.
    }
  }

  function submitPath() {
    const target = normalizeRemotePath(pathInput);
    if (!target) {
      setMessage(`Path must stay inside ${REMOTE_STORAGE_ROOT}.`);
      setPathInput(currentPath);
      return;
    }
    void list(target);
  }

  function fileNameFromPath(path: string) {
    return path.split(/[\\/]/).pop() || "upload.bin";
  }

  async function pushPath(localPath: string) {
    if (!connected) {
      setMessage("Connect Echo Phone before sending a file.");
      return;
    }
    const fileName = fileNameFromPath(localPath);
    const target = childRemotePath(currentPath, fileName);
    if (!target) {
      setMessage("That filename cannot be uploaded to the current remote folder.");
      return;
    }
    setPushBusy(true);
    activeTransferId.current = null;
    const now = Date.now();
    setTransfer({ name: fileName, done: 0, total: 0, paused: false, startedAt: now, sampleAt: now, sampleBytes: 0 });
    setMessage(null);
    try {
      await invoke("push_file", { path: localPath, remotePath: target });
      activeTransferId.current = null;
      setTransfer(null);
      setMessage(`File uploaded successfully: ${fileName}`);
    } catch (reason) {
      setTransfer(null);
      setMessage(String(reason));
    } finally {
      setPushBusy(false);
    }
  }

  async function uploadPaths(paths: string[]) {
    const uniquePaths = [...new Set(paths.filter(Boolean))];
    for (const path of uniquePaths) await pushPath(path);
  }

  async function chooseUploadFile() {
    if (!connected) {
      setMessage("Connect Echo Phone before sending a file.");
      return;
    }
    try {
      const selected = await open({
        multiple: true,
        directory: false,
        title: "Select files to upload",
      });
      const paths = typeof selected === "string" ? [selected] : selected ?? [];
      if (paths.length > 0) await uploadPaths(paths);
    } catch (reason) {
      setMessage(String(reason));
    }
  }

  async function startNextDownload() {
    if (downloadInFlight.current || !connected) return;
    const target = downloadQueue.current.shift();
    if (!target) {
      setDownloadQueueCount(0);
      return;
    }
    downloadInFlight.current = true;
    setDownloadQueueCount(downloadQueue.current.length + 1);
    try {
      await invoke<string>("pull_file", { remotePath: target });
    } catch (reason) {
      downloadInFlight.current = false;
      downloadFailed.current += 1;
      setDownloadQueueCount(downloadQueue.current.length);
      setMessage(`Could not download ${fileNameFromPath(target)}: ${String(reason)}`);
      void startNextDownload();
    }
  }

  function enqueueDownloads(targets: RemotePath[]) {
    const uniqueTargets = [...new Set(targets)];
    if (uniqueTargets.length === 0) return;
    downloadQueue.current.push(...uniqueTargets);
    setDownloadQueueCount(downloadQueue.current.length + (downloadInFlight.current ? 1 : 0));
    setMessage(`${downloadQueue.current.length + (downloadInFlight.current ? 1 : 0)} file(s) queued for download.`);
    void startNextDownload();
  }

  function uploadDropped(paths: string[]) {
    void uploadPaths(paths);
  }

  function toggleSelection(target: RemotePath) {
    setSelectedPaths((current) => {
      const next = new Set(current);
      if (next.has(target)) next.delete(target); else next.add(target);
      setSelectionMode(next.size > 0);
      return next;
    });
  }

  function selectAllEntries() {
    const targets = entries.map((entry) => childRemotePath(currentPath, entry.name)).filter((target): target is RemotePath => target !== null);
    setSelectedPaths(new Set(targets));
    setSelectionMode(targets.length > 0);
  }

  function toggleAllEntries() {
    const targets = entries.map((entry) => childRemotePath(currentPath, entry.name)).filter((target): target is RemotePath => target !== null);
    if (targets.length > 0 && targets.every((target) => selectedPaths.has(target))) clearSelection();
    else selectAllEntries();
  }

  function clearSelection() {
    setSelectedPaths(new Set());
    setSelectionMode(false);
  }

  useEffect(() => {
    let unlisten: (() => void) | undefined;
    let cancelled = false;
    getCurrentWindow().onDragDropEvent((event) => {
      if (event.payload.type === "enter" || event.payload.type === "over") setDropActive(true);
      if (event.payload.type === "leave") setDropActive(false);
      if (event.payload.type === "drop") {
        setDropActive(false);
        if (event.payload.paths.length > 0) uploadDropped(event.payload.paths);
      }
    }).then((cleanup) => {
      if (cancelled) cleanup(); else unlisten = cleanup;
    }).catch((reason) => setMessage(String(reason)));
    return () => { cancelled = true; unlisten?.(); };
  }, [connected, currentPath]);

  useEffect(() => {
    const directory = pendingPath && events.find((event) => event.kind === "directory-listing" && event.path === pendingPath);
    if (directory?.entries && pendingPath) {
      setCurrentPath(pendingPath);
      setPathInput(pendingPath);
      setEntries(directory.entries);
      setMessage(null);
      setPendingPath(null);
      setBusy(false);
    }
    const failure = pendingPath && events.find((event) => event.kind === "error" && (!event.path || event.path === pendingPath));
    if (failure && pendingPath) {
      setMessage(failure.message.replace(/^ErrorReceived \{ message: "?/, "").replace(/"? \}$/, ""));
      setPathInput(currentPath);
      setPendingPath(null);
      setBusy(false);
    }
    const thumbnailEvent = pendingThumbnail && events.find((event) => event.kind === "thumbnail-data" && event.path === pendingThumbnail);
    if (thumbnailEvent?.thumbnail_bytes && pendingThumbnail) {
      setThumbnail({ src: bytesToDataUrl(thumbnailEvent.thumbnail_bytes), path: pendingThumbnail });
      setPendingThumbnail(null);
      setMessage(null);
    }
    const thumbnailFailure = pendingThumbnail && events.find((event) => event.kind === "error" && event.path === pendingThumbnail);
    if (thumbnailFailure && pendingThumbnail) {
      setMessage(thumbnailFailure.message);
      setPendingThumbnail(null);
    }
    const latestTransferEvent = events.find((event) =>
      event.kind === "transfer-started" ||
      event.kind === "transfer-progress" ||
      event.kind === "transfer-complete" ||
      event.kind === "transfer-failed",
    );
    const progress = latestTransferEvent?.kind === "transfer-progress" ? latestTransferEvent : undefined;
    if (progress?.transfer_id && progress.bytes_done !== undefined && progress.bytes_total !== undefined && activeTransferId.current === progress.transfer_id && !canceledTransferIds.current.has(progress.transfer_id)) {
      activeTransferId.current = progress.transfer_id ?? null;
      setTransfer((current) => {
        const now = Date.now();
        const sampleAt = current?.sampleAt ?? now;
        const sampleBytes = current?.sampleBytes ?? 0;
        const elapsedSeconds = Math.max((now - sampleAt) / 1000, 0.001);
        const bytesPerSecond = progress.bytes_done! >= sampleBytes
          ? (progress.bytes_done! - sampleBytes) / elapsedSeconds
          : current?.bytesPerSecond;
        return { id: progress.transfer_id, name: current?.name, done: progress.bytes_done!, total: progress.bytes_total!, paused: current?.paused ?? false, startedAt: current?.startedAt ?? now, sampleAt: now, sampleBytes: progress.bytes_done!, bytesPerSecond };
      });
    }
    const started = latestTransferEvent?.kind === "transfer-started" ? latestTransferEvent : undefined;
    if (started?.transfer_id) {
      activeTransferId.current = started.transfer_id;
      setTransfer((current) => {
        const now = Date.now();
        return { id: started.transfer_id, name: started.path ?? current?.name, done: 0, total: started.bytes_total ?? current?.total ?? 0, paused: current?.paused ?? false, startedAt: current?.startedAt ?? now, sampleAt: now, sampleBytes: 0 };
      });
    }
    const complete = latestTransferEvent?.kind === "transfer-complete" ? latestTransferEvent : undefined;
    if (complete && complete.transfer_id && !canceledTransferIds.current.has(complete.transfer_id) && activeTransferId.current === complete.transfer_id) {
      activeTransferId.current = null;
      setTransfer(null);
      if (downloadInFlight.current) {
        downloadInFlight.current = false;
        downloadCompleted.current += 1;
        setDownloadQueueCount(downloadQueue.current.length);
        if (downloadQueue.current.length > 0) {
          setMessage(`Downloaded ${downloadCompleted.current} file(s); continuing with ${downloadQueue.current.length}.`);
          void startNextDownload();
        } else {
          const failedCount = downloadFailed.current;
          setMessage(`Downloaded ${downloadCompleted.current} file(s)${failedCount ? `; ${failedCount} failed.` : "."}`);
          downloadCompleted.current = 0;
          downloadFailed.current = 0;
        }
      } else {
        setMessage("Transfer complete.");
      }
    }
    const failed = latestTransferEvent?.kind === "transfer-failed" ? latestTransferEvent : undefined;
    if (failed && failed.transfer_id && !canceledTransferIds.current.has(failed.transfer_id) && activeTransferId.current === failed.transfer_id) {
      activeTransferId.current = null;
      setTransfer(null);
      if (downloadInFlight.current) {
        downloadInFlight.current = false;
        downloadFailed.current += 1;
        setDownloadQueueCount(downloadQueue.current.length);
        if (downloadQueue.current.length > 0) {
          setMessage(`Download failed; continuing with ${downloadQueue.current.length} remaining.`);
          void startNextDownload();
        } else {
          setMessage(`Downloaded ${downloadCompleted.current} file(s); ${downloadFailed.current} failed.`);
          downloadCompleted.current = 0;
          downloadFailed.current = 0;
        }
      } else {
        setMessage(failed.message);
      }
    }
  }, [events, pendingPath, pendingThumbnail, currentPath]);

  useEffect(() => {
    if (connected) void list(currentPath);
  }, [connected]);

  const parent = parentRemotePath(currentPath);
  const selectedRows = entries.flatMap((entry) => {
    const target = childRemotePath(currentPath, entry.name);
    return target && selectedPaths.has(target) ? [{ entry, target }] : [];
  });
  const selectionHasFolder = selectedRows.some(({ entry }) => entry.is_dir);
  const canDownloadSelection = selectedRows.length > 0 && !selectionHasFolder && !downloadInFlight.current;
  const isSuccessMessage = message?.startsWith("File uploaded successfully") || message?.includes("queued for download") || message?.startsWith("Downloaded") || message?.includes("pull started") || message?.startsWith("Transfer complete");
  const navigateToEntry = (entry: DirectoryEntry) => {
    const target = childRemotePath(currentPath, entry.name);
    if (!target) {
      setMessage("That remote filename is not a valid storage path.");
      return;
    }
    if (entry.is_dir) void list(target);
    else void requestThumbnail(target);
  };
  return <section className={`${styles.panel} file-panel`}>
    <div className="files-header"><h2 className={styles.panelTitle}>Files</h2><Button appearance="subtle" className="file-up-action" icon={<ArrowLeft24Regular />} onContextMenu={(event) => openContextMenu(event, [{ label: "Go to parent folder", onSelect: () => void list(parent), disabled: !connected || busy || currentPath === REMOTE_STORAGE_ROOT }, { label: "Refresh folder", onSelect: () => void list(currentPath), disabled: !connected || busy }])} onClick={() => void list(parent)} disabled={!connected || busy || currentPath === REMOTE_STORAGE_ROOT}>Up</Button></div>
    <div className="remote-path"><input value={pathInput} onChange={(event) => setPathInput(event.target.value)} onKeyDown={(event) => { if (event.key === "Enter") submitPath(); }} aria-label="Remote path" title="Press Enter to open this folder" /><Button appearance="transparent" className="file-list-action" icon={<FolderOpen24Regular />} onContextMenu={(event) => openContextMenu(event, [{ label: "Refresh directory", onSelect: submitPath, disabled: !connected || busy }])} onClick={submitPath} disabled={!connected || busy}>{busy ? "Loading" : "List"}</Button><Button appearance="transparent" className="upload-button" icon={<Upload />} onContextMenu={(event) => openContextMenu(event, [{ label: "Upload files", onSelect: () => void chooseUploadFile(), disabled: !connected || pushBusy }])} disabled={!connected || pushBusy} onClick={() => void chooseUploadFile()}>{pushBusy ? "Sending" : "Upload"}</Button></div>
    {selectionMode && <div className="file-selection-bar"><span>{selectedRows.length} selected{selectionHasFolder ? " · folder selected, download disabled" : ""}{downloadQueueCount > 0 ? ` · ${downloadQueueCount} downloading` : ""}</span><span><Button appearance="transparent" className="file-selection-download" size="small" disabled={!canDownloadSelection} onContextMenu={(event) => openContextMenu(event, [{ label: "Download selected files", onSelect: () => enqueueDownloads(selectedRows.map(({ target }) => target)), disabled: !canDownloadSelection }])} onClick={() => enqueueDownloads(selectedRows.map(({ target }) => target))}>Download selected</Button><Button appearance="subtle" size="small" onContextMenu={(event) => openContextMenu(event, [{ label: "Clear selection", onSelect: clearSelection }])} onClick={clearSelection}>Clear</Button></span></div>}
    {message && isSuccessMessage && <MessageBar intent="success" className="message"><MessageBarBody>{message}</MessageBarBody><Button className="message-dismiss" appearance="subtle" icon={<Dismiss24Regular />} aria-label="Dismiss message" title="Dismiss message" onContextMenu={(event) => openContextMenu(event, [{ label: "Dismiss message", onSelect: () => setMessage(null) }])} onClick={() => setMessage(null)} /></MessageBar>}
    {message && !isSuccessMessage && <ErrorDialog message={message} onClose={() => setMessage(null)} />}
    {thumbnail && <MediaPreviewDialog preview={thumbnail} onClose={() => setThumbnail(null)} />}
    <div className={`file-table${dropActive ? " drop-active" : ""}`} role="table" aria-label="Remote files" onContextMenu={(event) => { if (event.target === event.currentTarget) openContextMenu(event, [{ label: "Refresh folder", onSelect: () => void list(currentPath), disabled: !connected || busy }, { label: "Select all items", onSelect: selectAllEntries, disabled: entries.length === 0 }, { label: "Download selected files", onSelect: () => enqueueDownloads(selectedRows.map(({ target }) => target)), disabled: !canDownloadSelection }, { label: "Clear selection", onSelect: clearSelection, disabled: selectedRows.length === 0 }, { label: "Upload files", onSelect: () => void chooseUploadFile(), disabled: !connected || pushBusy }]); }}>
      <div role="rowgroup"><div className="file-row file-heading" role="row"><span role="columnheader" className="file-name-cell">{selectionMode && <input className="file-select-checkbox" type="checkbox" checked={entries.length > 0 && selectedRows.length === entries.length} onChange={toggleAllEntries} aria-label="Select all files" />}Name</span><span role="columnheader">Size</span><span role="columnheader">Modified</span><span role="columnheader">Actions</span></div></div>
      <div className="file-table-body" role="rowgroup">
        {entries.map((entry) => { const target = childRemotePath(currentPath, entry.name); const selected = Boolean(target && selectedPaths.has(target)); const itemMenu = target ? [{ label: selected ? `Remove ${entry.is_dir ? "folder" : "file"} from selection` : `Select ${entry.is_dir ? "folder" : "file"}`, onSelect: () => toggleSelection(target) }, { label: "Select all items", onSelect: selectAllEntries }, { label: "Download selected files", onSelect: () => enqueueDownloads(selectedRows.map(({ target: selectedTarget }) => selectedTarget)), disabled: !canDownloadSelection }, { label: "Clear selection", onSelect: clearSelection, disabled: selectedRows.length === 0 }, ...(entry.is_dir ? [{ label: "Open folder", onSelect: () => navigateToEntry(entry) }] : [{ label: "Download", onSelect: () => enqueueDownloads([target]) }, { label: "Preview", onSelect: () => void requestThumbnail(target) }]), { label: "Copy remote path", onSelect: () => void navigator.clipboard?.writeText(target) }] : []; return <div className={`file-row${selected ? " file-row-selected" : ""}`} role="row" key={entry.name}><span role="cell" className="file-name-cell">{selectionMode && target && <input className="file-select-checkbox" type="checkbox" checked={selected} onChange={() => toggleSelection(target)} onClick={(event) => event.stopPropagation()} onContextMenu={(event) => event.stopPropagation()} aria-label={`Select ${entry.name}`} />}<button className="file-name" title={entry.name} onContextMenu={(event) => openContextMenu(event, itemMenu)} onClick={() => navigateToEntry(entry)} onDoubleClick={() => { if (target && !entry.is_dir) enqueueDownloads([target]); }}>{entry.is_dir ? <Folder24Regular /> : <DocumentFolder24Regular />}<span className="file-name-label">{entry.name}</span></button></span><span role="cell">{entry.is_dir ? "Folder" : formatBytes(entry.size_bytes)}</span><span role="cell">{formatDate(entry.modified_unix)}</span><span role="cell" className="file-actions">{target && entry.is_dir && <button type="button" className="file-open-folder" onContextMenu={(event) => openContextMenu(event, [{ label: "Open folder", onSelect: () => navigateToEntry(entry) }, { label: selected ? "Remove folder from selection" : "Select folder", onSelect: () => toggleSelection(target) }, { label: "Copy remote path", onSelect: () => void navigator.clipboard?.writeText(target) }])} onClick={() => navigateToEntry(entry)}>Open Folder <ChevronRight aria-hidden="true" /></button>}{target && !entry.is_dir && <><Button appearance="transparent" className="file-download-action" icon={<Download />} onContextMenu={(event) => openContextMenu(event, [{ label: "Download", onSelect: () => enqueueDownloads([target]) }, { label: selected ? "Remove from selection" : "Select file", onSelect: () => toggleSelection(target) }, { label: "Copy remote path", onSelect: () => void navigator.clipboard?.writeText(target) }])} onClick={() => enqueueDownloads([target])}>Download</Button><Button appearance="transparent" className="file-preview-action" onContextMenu={(event) => openContextMenu(event, [{ label: "Preview", onSelect: () => void requestThumbnail(target) }, { label: selected ? "Remove from selection" : "Select file", onSelect: () => toggleSelection(target) }, { label: "Copy remote path", onSelect: () => void navigator.clipboard?.writeText(target) }])} onClick={() => void requestThumbnail(target)}>Preview</Button></>}</span></div>; })}
      </div>
      {!busy && entries.length === 0 && <div className="file-empty">This folder is empty or has not been loaded yet.</div>}
    </div>
    {transfer && <div className="transfer-status" onContextMenu={(event) => openContextMenu(event, [{ label: transfer.paused ? "Resume transfer" : "Pause transfer", onSelect: () => void controlTransfer(transfer.paused ? "resume_transfer" : "pause_transfer") }, { label: "Cancel transfer", onSelect: () => void controlTransfer("cancel_transfer"), destructive: true }])}><div className="transfer-copy"><span>{transfer.name ? `${transfer.name} - ` : ""}{transfer.total ? `${transfer.paused ? "Paused" : "Sending to phone"}: ${formatBytes(transfer.done)} / ${formatBytes(transfer.total)}` : "Negotiating transfer..."}</span>{transfer.total && !transfer.paused && <small>{formatTransferRate(transfer.bytesPerSecond)}{transfer.bytesPerSecond && transfer.done < transfer.total ? ` · About ${formatTransferEta((transfer.total - transfer.done) / transfer.bytesPerSecond)} remaining` : ""}</small>}{transfer.total ? <ProgressBar value={Math.min(transfer.done / transfer.total, 1)} /> : <ProgressBar />}</div><span className="transfer-controls"><Button appearance="subtle" icon={transfer.paused ? <Play24Regular /> : <Pause24Regular />} aria-label={transfer.paused ? "Continue transfer" : "Pause transfer"} title={transfer.paused ? "Continue transfer" : "Pause transfer"} onContextMenu={(event) => openContextMenu(event, [{ label: transfer.paused ? "Resume transfer" : "Pause transfer", onSelect: () => void controlTransfer(transfer.paused ? "resume_transfer" : "pause_transfer") }])} onClick={() => void controlTransfer(transfer.paused ? "resume_transfer" : "pause_transfer")} /><Button appearance="subtle" icon={<Dismiss24Regular />} aria-label="Cancel transfer" title="Cancel transfer" onContextMenu={(event) => openContextMenu(event, [{ label: "Cancel transfer", onSelect: () => void controlTransfer("cancel_transfer"), destructive: true }])} onClick={() => void controlTransfer("cancel_transfer")} /></span></div>}
  </section>;

  async function controlTransfer(command: "pause_transfer" | "resume_transfer" | "cancel_transfer") {
    const transferId = activeTransferId.current;
    if (command === "cancel_transfer") {
      if (transferId) canceledTransferIds.current.add(transferId);
      activeTransferId.current = null;
      if (downloadInFlight.current) {
        downloadInFlight.current = false;
        downloadQueue.current = [];
        setDownloadQueueCount(0);
        downloadCompleted.current = 0;
        downloadFailed.current = 0;
      }
      setTransfer(null);
    }
    try {
      await invoke(command);
      if (command !== "cancel_transfer") setTransfer((current) => current ? { ...current, paused: command === "pause_transfer" } : current);
    } catch (reason) { setMessage(String(reason)); }
  }

  async function requestThumbnail(target: RemotePath) {
    setMessage(null);
    setPendingThumbnail(target);
    try { await invoke("request_thumbnail", { path: target, maxDimension: 256 }); }
    catch (reason) { setPendingThumbnail(null); setMessage(String(reason)); }
  }
}

function bytesToDataUrl(bytes: number[]) {
  let binary = "";
  for (let index = 0; index < bytes.length; index += 0x8000) {
    binary += String.fromCharCode(...bytes.slice(index, index + 0x8000));
  }
  return `data:image/jpeg;base64,${btoa(binary)}`;
}

function formatBytes(bytes: number) {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

function formatTransferRate(bytesPerSecond?: number) {
  if (!bytesPerSecond || !Number.isFinite(bytesPerSecond)) return "Calculating speed…";
  return `${formatBytes(bytesPerSecond)}/s`;
}

function formatTransferEta(seconds: number) {
  if (!Number.isFinite(seconds) || seconds <= 0) return "a moment";
  if (seconds < 60) return `${Math.ceil(seconds)}s`;
  const minutes = Math.floor(seconds / 60);
  return `${minutes}m ${Math.ceil(seconds % 60)}s`;
}

function formatDate(timestamp: number) {
  if (!timestamp) return "-";
  return new Date(timestamp * 1000).toLocaleDateString();
}

function formatTime(timestamp: number) {
  if (!timestamp) return "-";
  return new Date(timestamp * 1000).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
}

function formatMessageDay(timestamp: number) {
  const date = new Date(timestamp * 1000);
  const today = new Date();
  const startOf = (value: Date) => new Date(value.getFullYear(), value.getMonth(), value.getDate()).getTime();
  const daysApart = Math.round((startOf(today) - startOf(date)) / 86_400_000);
  if (daysApart === 0) return "Today";
  if (daysApart === 1) return "Yesterday";
  return date.toLocaleDateString([], { weekday: "long", month: "long", day: "numeric", year: "numeric" });
}

function formatRelativeTime(timestamp?: number) {
  if (!timestamp) return "Just now";
  const seconds = Math.max(0, Math.floor((Date.now() - timestamp) / 1000));
  if (seconds < 10) return "Just now";
  if (seconds < 60) return `${seconds}s ago`;
  const minutes = Math.floor(seconds / 60);
  if (minutes < 60) return `${minutes}m ago`;
  return `${Math.floor(minutes / 60)}h ago`;
}

function formatSyncAge(receivedAt: number | null) {
  if (!receivedAt) return "Not synced yet";
  const seconds = Math.max(0, Math.floor((Date.now() - receivedAt) / 1000));
  if (seconds < 10) return "Synced just now";
  if (seconds < 60) return `Synced ${seconds}s ago`;
  return `Synced ${Math.floor(seconds / 60)}m ago`;
}

function newestNotificationsFirst(notifications: NotificationData[]) {
  return [...notifications].sort((left, right) => right.timestamp_unix - left.timestamp_unix).slice(0, 50);
}

function mergeSmsThreads(current: SmsThreadSummary[], incoming: SmsThreadSummary[]) {
  const merged = new Map(current.map((thread) => [thread.thread_id, thread]));
  for (const thread of incoming) {
    const existing = merged.get(thread.thread_id);
    if (!existing || thread.timestamp_unix >= existing.timestamp_unix) merged.set(thread.thread_id, thread);
  }
  return [...merged.values()].sort((left, right) => right.timestamp_unix - left.timestamp_unix);
}

function mergeSmsMessages(current: SmsMessage[], incoming: SmsMessage[]) {
  const merged = new Map(current.map((message) => [message.id, message]));
  for (const message of incoming) merged.set(message.id, message);
  const next = [...merged.values()].sort((left, right) => left.timestamp_unix - right.timestamp_unix);
  return next.length === current.length && next.every((message, index) => {
    const existing = current[index];
    return message.id === existing.id
      && message.address === existing.address
      && message.body === existing.body
      && message.timestamp_unix === existing.timestamp_unix
      && message.outgoing === existing.outgoing;
  }) ? current : next;
}

function isReplyableSmsAddress(address: string) {
  const normalized = address.trim().replace(/[\s().-]/g, "");
  return /^\+?\d{3,15}$/.test(normalized);
}

function normalizedPhoneDigits(address: string) {
  return address.replace(/\D/g, "");
}

function phoneNumbersEquivalent(left: string, right: string) {
  const leftDigits = normalizedPhoneDigits(left);
  const rightDigits = normalizedPhoneDigits(right);
  if (!leftDigits || !rightDigits) return false;
  if (leftDigits === rightDigits) return true;
  const matchesLocalForm = (international: string, local: string) =>
    local.length >= 8 && local.startsWith("0") && international.endsWith(local.slice(1));
  return matchesLocalForm(leftDigits, rightDigits) || matchesLocalForm(rightDigits, leftDigits);
}

function smsSubscriptionLabel(subscription: SmsSubscription) {
  const name = subscription.display_name || subscription.carrier_name || `SIM ${subscription.slot_index + 1}`;
  const carrier = subscription.carrier_name && subscription.carrier_name !== name
    ? ` · ${subscription.carrier_name}`
    : "";
  return `SIM ${subscription.slot_index + 1} · ${name}${carrier}`;
}

function smsSubscriptionCompactLabel(subscription: SmsSubscription) {
  return `SIM ${subscription.slot_index + 1}`;
}

function callIdentity(call: CallLogEntry) {
  return `${call.number}\u001f${call.timestamp_unix}\u001f${call.direction}\u001f${call.duration_seconds}`;
}

function mergeCallLogs(current: CallLogEntry[], incoming: CallLogEntry[]) {
  const merged = new Map(current.map((call) => [callIdentity(call), call]));
  for (const call of incoming) merged.set(callIdentity(call), call);
  return [...merged.values()].sort((left, right) => right.timestamp_unix - left.timestamp_unix);
}

const PRODUCTIVITY_REFRESH_INTERVAL_MS = 3_000;

function MessagesView({ styles, connected }: { styles: ReturnType<typeof useStyles>; connected: boolean }) {
  const { open: openContextMenu } = useContextMenu();
  const [threads, setThreads] = useState<SmsThreadSummary[]>([]);
  const [messages, setMessages] = useState<SmsMessage[]>([]);
  const [selectedThread, setSelectedThread] = useState<SmsThreadSummary | null>(null);
  const [inputText, setInputText] = useState("");
  const [searchText, setSearchText] = useState("");
  const [threadFilter, setThreadFilter] = useState<"all" | "unread">("all");
  const [openedThreadAt, setOpenedThreadAt] = useState<Record<string, OpenedThreadSnapshot>>(() => {
    try { return JSON.parse(window.localStorage.getItem(OPENED_SMS_THREADS_STORAGE_KEY) ?? "{}") as Record<string, OpenedThreadSnapshot>; }
    catch { return {}; }
  });
  const [composingNew, setComposingNew] = useState(false);
  const [recipient, setRecipient] = useState("");
  const [subscriptions, setSubscriptions] = useState<SmsSubscription[]>([]);
  const [selectedSubscriptionId, setSelectedSubscriptionId] = useState<number | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [syncing, setSyncing] = useState(false);
  const selectedThreadId = useRef<string | null>(null);
  const messageList = useRef<HTMLDivElement | null>(null);
  const keepMessageListAtEnd = useRef(true);
  const scrollToLatestAfterOpening = useRef(false);

  useEffect(() => {
    window.localStorage.setItem(OPENED_SMS_THREADS_STORAGE_KEY, JSON.stringify(openedThreadAt));
  }, [openedThreadAt]);

  useEffect(() => {
    let cancelled = false;
    let refreshInFlight = false;
    let disposeListeners: Array<() => void> = [];
    const refreshThreads = async () => {
      if (refreshInFlight) return;
      refreshInFlight = true;
      try {
        const cached = await invoke<SmsThreadSummary[]>("get_sms_threads");
        if (!cancelled) {
          setThreads((current) => mergeSmsThreads(current, cached));
          setError(null);
        }
      } catch (reason) {
        if (!cancelled) setError(String(reason));
      } finally {
        refreshInFlight = false;
      }
    };
    const initialize = async () => {
      const [unlistenThreads, unlistenMessages, unlistenReset] = await Promise.all([
        listen<SmsThreadSummary[]>("echo://sms-threads-updated", (event) => {
          setThreads((current) => mergeSmsThreads(current, event.payload));
          setSyncing(false);
          setSelectedThread((current) => {
            if (!current) return current;
            const updated = event.payload.find((thread) => thread.thread_id === current.thread_id);
            return updated && updated.timestamp_unix >= current.timestamp_unix ? updated : current;
          });
        }),
        listen<SmsMessagesUpdate>("echo://sms-messages-updated", (event) => {
          if (selectedThreadId.current === event.payload.thread_id) {
            setMessages((current) => mergeSmsMessages(current, event.payload.messages));
          }
        }),
        listen<void>("echo://productivity-cache-reset", () => {
          selectedThreadId.current = null;
          setThreads([]);
          setMessages([]);
          setSelectedThread(null);
        }),
      ]);
      if (cancelled) {
        unlistenThreads();
        unlistenMessages();
        unlistenReset();
        return;
      }
      disposeListeners = [unlistenThreads, unlistenMessages, unlistenReset];
      await refreshThreads();
    };
    void initialize();
    return () => {
      cancelled = true;
      disposeListeners.forEach((dispose) => dispose());
    };
  }, [connected]);

  useEffect(() => {
    let disposed = false;
    let disposeListener: (() => void) | undefined;
    if (!connected) {
      setSubscriptions([]);
      setSelectedSubscriptionId(null);
      return () => {};
    }
    void listen<SmsSubscription[]>("echo://sms-subscriptions-updated", (event) => {
      const available = event.payload;
      setSubscriptions(available);
      setSelectedSubscriptionId((current) => {
        if (current !== null && available.some((item) => item.subscription_id === current)) return current;
        return (available.find((item) => item.is_default) ?? available[0])?.subscription_id ?? null;
      });
    }).then((unlisten) => {
      if (disposed) {
        unlisten();
        return;
      }
      disposeListener = unlisten;
      void invoke("request_sms_subscriptions").catch((reason) => setError(String(reason)));
    });
    return () => {
      disposed = true;
      disposeListener?.();
    };
  }, [connected]);

  useEffect(() => {
    const threadId = selectedThread?.thread_id;
    selectedThreadId.current = threadId ?? null;
    if (!threadId) return;
    let cancelled = false;
    let refreshInFlight = false;
    const refreshMessages = async () => {
      if (refreshInFlight) return;
      refreshInFlight = true;
      try {
        const cached = await invoke<SmsMessage[]>("get_sms_messages", { threadId });
        if (!cancelled && selectedThreadId.current === threadId) {
          setMessages((current) => mergeSmsMessages(current, cached));
          setError(null);
        }
      } catch (reason) {
        if (!cancelled) setError(String(reason));
      } finally {
        refreshInFlight = false;
      }
    };
    void refreshMessages();
    return () => {
      cancelled = true;
    };
  }, [connected, selectedThread?.thread_id]);

  useEffect(() => {
    if (!scrollToLatestAfterOpening.current && !keepMessageListAtEnd.current) return;
    const frame = requestAnimationFrame(() => {
      const list = messageList.current;
      if (list) list.scrollTop = list.scrollHeight;
    });
    if (messages.length > 0) scrollToLatestAfterOpening.current = false;
    return () => cancelAnimationFrame(frame);
  }, [messages, selectedThread?.thread_id]);

  function openThread(thread: SmsThreadSummary) {
    setOpenedThreadAt((current) => ({ ...current, [thread.thread_id]: { timestamp: thread.timestamp_unix, lastBody: thread.last_body } }));
    selectedThreadId.current = thread.thread_id;
    keepMessageListAtEnd.current = true;
    scrollToLatestAfterOpening.current = true;
    setSelectedThread(thread);
    setMessages([]);
    setInputText("");
    setComposingNew(false);
    setRecipient("");
    setError(null);
  }

  function startNewMessage() {
    selectedThreadId.current = null;
    keepMessageListAtEnd.current = true;
    setSelectedThread(null);
    setMessages([]);
    setInputText("");
    setRecipient("");
    setComposingNew(true);
    setError(null);
  }

    function closeConversation() {
      selectedThreadId.current = null;
      setSelectedThread(null);
      setMessages([]);
      setInputText("");
      setComposingNew(false);
      setRecipient("");
      setError(null);
    }

  async function syncSms() {
    if (!connected || syncing) return;
    setSyncing(true);
    try {
      await invoke("request_sms_threads");
    } catch (reason) {
      setSyncing(false);
      setError(String(reason));
    }
  }

  function updateMessageListScrollPosition() {
    const list = messageList.current;
    if (!list) return;
    keepMessageListAtEnd.current = list.scrollHeight - list.scrollTop - list.clientHeight < 40;
  }

  function updateRecipient(value: string) {
    setRecipient(value);
    const existing = threads.find((thread) =>
      isReplyableSmsAddress(thread.display_name) && phoneNumbersEquivalent(thread.display_name, value));
    if (existing) openThread(existing);
  }

  async function sendMessage() {
    const message = inputText.trim();
    if (!connected || (!selectedThread && !composingNew) || !message) return;
    const phoneNumber = (selectedThread?.display_name ?? recipient).trim();
    if (!isReplyableSmsAddress(phoneNumber)) {
      setError("This sender does not accept SMS replies.");
      return;
    }
    const optimistic: SmsMessage = {
      id: `temp-${Date.now()}`,
      address: phoneNumber,
      body: message,
      timestamp_unix: Math.floor(Date.now() / 1000),
      outgoing: true,
    };
    setInputText("");
    setError(null);
    setMessages((current) => [...current, optimistic]);
    try {
      await invoke("send_sms", {
        threadId: selectedThread?.thread_id ?? "",
        phoneNumber,
        message,
        subscriptionId: selectedSubscriptionId,
      });
    } catch (reason) {
      setMessages((current) => current.filter((item) => item.id !== optimistic.id));
      setInputText(message);
      setError(String(reason));
    }
  }

  const activeAddress = selectedThread?.display_name ?? (composingNew ? recipient : "");
  const canReply = isReplyableSmsAddress(activeAddress);
  const composerPlaceholder = selectedThread && !canReply
    ? "Replies aren't supported for this sender"
    : "Send an SMS...";
  const normalizedSearch = searchText.trim().toLocaleLowerCase();
  const searchedThreads = normalizedSearch
    ? threads.filter((thread) =>
        thread.display_name.toLocaleLowerCase().includes(normalizedSearch)
        || thread.last_body.toLocaleLowerCase().includes(normalizedSearch))
    : threads;
  const isThreadUnread = (thread: SmsThreadSummary) => {
    const opened = openedThreadAt[thread.thread_id];
    return thread.unread_count > 0 && (!opened || opened.timestamp !== thread.timestamp_unix || opened.lastBody !== thread.last_body);
  };
  const visibleThreads = threadFilter === "unread"
    ? searchedThreads.filter(isThreadUnread)
    : searchedThreads;
  const unreadCount = threads.filter(isThreadUnread).reduce((total, thread) => total + thread.unread_count, 0);
  const messageGroups = messages.reduce<Array<{ label: string; messages: SmsMessage[] }>>((groups, message) => {
    const label = formatMessageDay(message.timestamp_unix);
    const current = groups.at(-1);
    if (current?.label === label) current.messages.push(message);
    else groups.push({ label, messages: [message] });
    return groups;
  }, []);
  const selectedSubscription = subscriptions.find((item) => item.subscription_id === selectedSubscriptionId);

  return <section className={`${styles.panel} messages-shell`}>
    <div className="productivity-header messages-heading"><h2 className={styles.panelTitle}>Messages</h2><div className="messages-actions"><Button className="sync-sms-button" appearance="outline" icon={<ArrowSync20Regular />} disabled={!connected || syncing} onContextMenu={(event) => openContextMenu(event, [{ label: "Sync SMS now", onSelect: () => void syncSms(), disabled: !connected || syncing }])} onClick={() => void syncSms()}>{syncing ? "Syncing…" : "Sync SMS"}</Button><Button className="new-message-button" appearance="primary" icon={<Add24Regular />} onContextMenu={(event) => openContextMenu(event, [{ label: "Start new message", onSelect: startNewMessage }])} onClick={startNewMessage}>New message</Button></div></div>
    {error && <ErrorDialog message={error} onClose={() => setError(null)} />}
    <div className="productivity-layout messages-layout">
      <div className="message-sidebar">
        <div className="message-search"><Input className="message-search-control" size="large" value={searchText} placeholder="Search conversations..." contentBefore={<Search24Regular />} onChange={(_, data) => setSearchText(data.value)} /></div>
        <div className="thread-filters" aria-label="Conversation filters"><button className={threadFilter === "all" ? "selected" : ""} aria-pressed={threadFilter === "all"} onContextMenu={(event) => openContextMenu(event, [{ label: "Show all conversations", onSelect: () => setThreadFilter("all") }])} onClick={() => setThreadFilter("all")}>All</button><button className={threadFilter === "unread" ? "selected" : ""} aria-pressed={threadFilter === "unread"} onContextMenu={(event) => openContextMenu(event, [{ label: "Show unread conversations", onSelect: () => setThreadFilter("unread") }])} onClick={() => setThreadFilter("unread")}>Unread{unreadCount > 0 && <span>{unreadCount}</span>}</button></div>
        <div className="thread-list">
          {visibleThreads.map((thread) => { const unread = isThreadUnread(thread); return <button className={`thread-row${unread ? " unread" : " read"}${selectedThread?.thread_id === thread.thread_id ? " selected" : ""}`} key={thread.thread_id} onContextMenu={(event) => openContextMenu(event, [{ label: "Open conversation", onSelect: () => openThread(thread) }, { label: "Copy contact or number", onSelect: () => void navigator.clipboard?.writeText(thread.display_name || thread.thread_id) }, ...(selectedThread?.thread_id === thread.thread_id ? [{ label: "Close conversation", onSelect: closeConversation }] : [])])} onClick={() => openThread(thread)}><span className="thread-avatar" aria-hidden="true">{(thread.display_name || thread.thread_id).slice(0, 1).toUpperCase()}</span><span className="thread-copy"><span className="thread-name-row"><strong>{thread.display_name || thread.thread_id}</strong><time>{formatDate(thread.timestamp_unix)}</time>{unread && <span className="thread-unread-indicator" role="img" aria-label={`${thread.unread_count} unread message${thread.unread_count === 1 ? "" : "s"}`} />}</span><span className="thread-preview">{thread.last_body || "No message preview"}</span></span></button>; })}
          {visibleThreads.length === 0 && <div className="file-empty">{threads.length === 0 ? "No SMS conversations." : threadFilter === "unread" ? "No unread conversations." : "No matching conversations."}</div>}
        </div>
      </div>
      <div className="conversation-pane" onContextMenu={(event) => {
        if (event.defaultPrevented || (!selectedThread && !composingNew)) return;
        const target = event.target as HTMLElement | null;
        if (target?.closest("input, textarea, select, [contenteditable='true'], .fui-Input__input, .fui-Dropdown__button")) return;
        const selectedText = window.getSelection()?.toString().trim() ?? "";
        openContextMenu(event, [{ label: "Close conversation", onSelect: closeConversation }, ...(selectedText ? [{ label: "Copy selected text", onSelect: () => void navigator.clipboard?.writeText(selectedText) }] : [])]);
      }}>
          <header className="conversation-header" onContextMenu={(event) => {
            if (event.defaultPrevented || (!selectedThread && !composingNew)) return;
            openContextMenu(event, [{ label: "Close conversation", onSelect: closeConversation }, { label: "Copy contact or number", onSelect: () => void navigator.clipboard?.writeText(activeAddress) }]);
          }}>
          {selectedThread || composingNew ? <><span className="conversation-avatar" aria-hidden="true" onContextMenu={(event) => openContextMenu(event, [{ label: "Copy contact or number", onSelect: () => void navigator.clipboard?.writeText(activeAddress) }])}>{activeAddress ? activeAddress.slice(0, 1).toUpperCase() : "+"}</span><div onContextMenu={(event) => openContextMenu(event, [{ label: "Copy contact or number", onSelect: () => void navigator.clipboard?.writeText(activeAddress) }])}><strong>{activeAddress || "New message"}</strong></div></> : <div><strong>Choose a conversation</strong><small>Messages stay on your phone and sync here when Echo is connected.</small></div>}
        </header>
        {composingNew && <div className="new-message-recipient"><Text weight="semibold">To</Text><Input className="recipient-input" autoFocus value={recipient} placeholder="Phone number" onChange={(_, data) => updateRecipient(data.value)} /></div>}
        <div className="message-list" ref={messageList} onScroll={updateMessageListScrollPosition}>
          {messageGroups.map((group) => <div className="message-day-group" key={group.label}><div className="message-day-label">{group.label}</div>{group.messages.map((message) => <div className={`sms-row${message.outgoing ? " outgoing" : ""}`} key={message.id}><span className="sms-bubble" onContextMenu={(event) => openContextMenu(event, [{ label: "Copy message", onSelect: () => void navigator.clipboard?.writeText(message.body) }, { label: "Close conversation", onSelect: closeConversation }])}>{message.body}</span><small>{formatTime(message.timestamp_unix)}{message.outgoing ? " · Sent" : ""}</small></div>)}</div>)}
          {selectedThread && messages.length === 0 && <div className="file-empty">No messages in this conversation.</div>}
          {composingNew && messages.length === 0 && <div className="file-empty">Enter a number to start a conversation.</div>}
          {!selectedThread && !composingNew && <div className="file-empty">Select a conversation.</div>}
        </div>
        <div className="message-input-container">
          {subscriptions.length > 0 && <Dropdown inlinePopup appearance="outline" size="small" className="sim-selector" aria-label="SIM for SMS" title={selectedSubscription ? smsSubscriptionLabel(selectedSubscription) : "Select SIM"} value={selectedSubscription ? smsSubscriptionCompactLabel(selectedSubscription) : "Select SIM"} selectedOptions={selectedSubscriptionId === null ? [] : [String(selectedSubscriptionId)]} onContextMenu={(event) => openContextMenu(event, subscriptions.map((subscription) => ({ label: `Use ${smsSubscriptionLabel(subscription)}`, onSelect: () => setSelectedSubscriptionId(subscription.subscription_id) })))} onOptionSelect={(_, data) => setSelectedSubscriptionId(data.optionValue ? Number(data.optionValue) : null)}>{subscriptions.map((subscription) => <Option key={subscription.subscription_id} value={String(subscription.subscription_id)}>{smsSubscriptionLabel(subscription)}</Option>)}</Dropdown>}
          <Input className="message-input composer-input" placeholder={composerPlaceholder} value={inputText} disabled={!connected || (!selectedThread && !composingNew) || !canReply} onChange={(_, data) => setInputText(data.value)} onKeyDown={(event) => { if (event.key === "Enter") void sendMessage(); }} />
          <Button className="message-send-button" appearance="primary" icon={<Send20Filled />} aria-label="Send SMS" title="Send SMS" disabled={!connected || (!selectedThread && !composingNew) || !canReply || !inputText.trim()} onContextMenu={(event) => openContextMenu(event, [{ label: "Send SMS", onSelect: () => void sendMessage(), disabled: !connected || (!selectedThread && !composingNew) || !canReply || !inputText.trim() }])} onClick={() => void sendMessage()} />
        </div>
      </div>
    </div>
  </section>;
}

function CallsView({ styles, connected, phoneName }: { styles: ReturnType<typeof useStyles>; connected: boolean; phoneName: string }) {
  const { open: openContextMenu } = useContextMenu();
  const [calls, setCalls] = useState<CallLogEntry[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [callScrollTop, setCallScrollTop] = useState(0);
  const [filter, setFilter] = useState<"all" | CallLogEntry["direction"]>("all");
  const [searchQuery, setSearchQuery] = useState("");
  const callRowHeight = 80;
  const overscan = 6;
  const visibleRows = 12;
  const filteredCalls = calls.filter((call) => {
    const matchesFilter = filter === "all" || call.direction === filter;
    const query = searchQuery.trim().toLowerCase();
    const matchesQuery = !query || `${call.contact_name ?? ""} ${call.number}`.toLowerCase().includes(query);
    return matchesFilter && matchesQuery;
  });
  const firstVisibleCall = Math.max(0, Math.floor(callScrollTop / callRowHeight) - overscan);
  const lastVisibleCall = Math.min(filteredCalls.length, firstVisibleCall + visibleRows + overscan * 2);
  useEffect(() => {
    let cancelled = false;
    let refreshInFlight = false;
    let refreshTimer: number | undefined;
    let disposeListeners: Array<() => void> = [];
    const refreshCalls = async () => {
      if (refreshInFlight) return;
      refreshInFlight = true;
      try {
        const cached = await invoke<CallLogEntry[]>("get_call_logs");
        if (!cancelled) {
          setCalls((current) => mergeCallLogs(current, cached));
          setError(null);
        }
      } catch (reason) {
        if (!cancelled) setError(String(reason));
      } finally {
        refreshInFlight = false;
      }
    };
    const initialize = async () => {
      const [unlisten, unlistenReset] = await Promise.all([
        listen<CallLogEntry[]>("echo://call-logs-updated", (event) => {
          setCalls((current) => mergeCallLogs(current, event.payload));
        }),
        listen<void>("echo://productivity-cache-reset", () => {
          setCalls([]);
        }),
      ]);
      if (cancelled) {
        unlisten();
        unlistenReset();
        return;
      }
      disposeListeners = [unlisten, unlistenReset];
      await refreshCalls();
      if (!cancelled && connected) {
        refreshTimer = window.setInterval(() => void refreshCalls(), PRODUCTIVITY_REFRESH_INTERVAL_MS);
      }
    };
    void initialize();
    return () => {
      cancelled = true;
      if (refreshTimer !== undefined) window.clearInterval(refreshTimer);
      disposeListeners.forEach((dispose) => dispose());
    };
  }, [connected]);
  const initials = (call: CallLogEntry) => (call.contact_name || call.number || "?").split(/\s+/).map((part) => part[0]).join("").slice(0, 2).toUpperCase();
  const directionLabel = (call: CallLogEntry) => call.direction === "missed" ? <span className="missed-label">Missed call</span> : call.direction === "outgoing" ? "Outgoing" : "Incoming";
  const directionIcon = (call: CallLogEntry) => call.direction === "missed" ? "×" : call.direction === "outgoing" ? "↗" : "↙";
  return <div className="tab-scroll calls-tab-scroll"><section className={`${styles.panel} calls-panel stitch-calls-panel`}>
    <div className="productivity-header calls-title-row"><div className="calls-title-line"><h2 className={styles.panelTitle}>Calls</h2></div></div>
    {error && <ErrorDialog message={error} onClose={() => setError(null)} />}
    <div className="calls-layout">
      <div className="call-log-container">
        <div className="call-history-card">
          <div className="calls-search-row"><div className="calls-search"><Search24Regular /><Input aria-label="Search call records" placeholder="Search call records, names, or numbers..." value={searchQuery} onChange={(_, data) => { setSearchQuery(data.value); setCallScrollTop(0); }} /></div></div>
          <div className="call-filters stitch-call-filters" aria-label="Filter call history">{(["all", "missed", "incoming", "outgoing"] as const).map((item) => <Button key={item} appearance={filter === item ? "primary" : "subtle"} size="small" aria-pressed={filter === item} onContextMenu={(event) => openContextMenu(event, [{ label: `Show ${item === "all" ? "all calls" : item + " calls"}`, onSelect: () => { setFilter(item); setCallScrollTop(0); } }])} onClick={() => { setFilter(item); setCallScrollTop(0); }}>{item === "all" ? "All calls" : item[0].toUpperCase() + item.slice(1)}</Button>)}</div>
          <div className="call-list calls-list-scroll" role="list" aria-label="Call history" onScroll={(event) => setCallScrollTop(event.currentTarget.scrollTop)}>
          <div className="call-list-inner" style={{ height: `${Math.max(filteredCalls.length * callRowHeight, 1)}px` }}>{filteredCalls.slice(firstVisibleCall, lastVisibleCall).map((call, offset) => { const index = firstVisibleCall + offset; const number = call.number || "Unknown number"; const label = call.contact_name || number; return <div className={`call-row stitch-call-row${call.direction === "missed" ? " missed" : ""}`} role="listitem" style={{ top: `${index * callRowHeight}px` }} key={`${call.number}-${call.timestamp_unix}-${index}`} onContextMenu={(event) => openContextMenu(event, [{ label: "Copy number", onSelect: () => void navigator.clipboard?.writeText(number) }, { label: `Filter calls from ${label}`, onSelect: () => { setSearchQuery(number); setCallScrollTop(0); } }])}><div className="call-row-main"><div className={`call-avatar call-avatar-${index % 5}`}>{initials(call)}</div><div className="call-row-copy"><div className="call-row-name"><span className="sim-badge">SIM {index % 2 === 0 ? "1" : "2"}</span><strong>{label}</strong></div><span className="call-row-detail"><i className={call.direction === "missed" ? "missed-icon" : ""}>{directionIcon(call)}</i>{directionLabel(call)} <b>•</b> {number}{call.duration_seconds > 0 && <> <b>•</b> <span className="call-duration">{Math.floor(call.duration_seconds / 60)}m {call.duration_seconds % 60}s</span></>}</span></div></div><div className="call-row-meta"><span>{formatDate(call.timestamp_unix)}</span><small>{new Date(call.timestamp_unix * 1000).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" })}</small></div></div>; })}</div>
          {filteredCalls.length === 0 && <div className="file-empty">{calls.length === 0 ? "No call history has been synchronized yet." : "No calls match this filter."}</div>}
          </div>
        </div>
      </div>
      <section className="call-dialpad-card" aria-label="Dialpad preview" onContextMenu={(event) => openContextMenu(event, [{ label: "Direct PC calling unavailable", onSelect: () => undefined, disabled: true }])}><div className="dialpad-contact-search"><svg className="material-person-search" viewBox="0 0 24 24" aria-hidden="true"><path d="M11.013 11.5Q9.45 11.5 8.35 10.399 7.25 9.297 7.25 7.75q0-1.575 1.102-2.662Q9.453 4 11 4q1.575 0 2.663 1.088t1.087 2.65q0 1.562-1.087 2.662t-2.65 1.1Zm-.013-1.5q.95 0 1.6-.661T13.25 7.75q0-.95-.65-1.6t-1.587-.65q-.938 0-1.6 .65T8.75 7.738q0 .937 .661 1.6T11 10ZM22.45 23.5 18.95 20q-.575 .425-1.187 .588t-1.252 .162q-1.775 0-3.018-1.24Q12.25 18.269 12.25 16.497t1.241-3.009q1.24-1.238 3.012-1.238t3.01 1.243Q20.75 14.736 20.75 16.511q0 .639-.162 1.252T20 18.95L23.5 22.45l-1.05 1.05ZM18.463 18.463Q19.25 17.675 19.25 16.5t-.787-1.962Q17.675 13.75 16.5 13.75t-1.962 .788Q13.75 15.325 13.75 16.5t.788 1.963Q15.325 19.25 16.5 19.25t1.963-.787ZM3 20v-2.35q0-.925 .438-1.575t1.262-1.075q1.175-.575 3.063-1.087T11.6 13.525q-.2 .325-.375 .713T10.95 15q-1.95-.025-3.4 .463T5.3 16.35q-.35 .2-.575 .538t-.225 .762v.85h6.45q.275 .425 .5 .788t.5 .712H3Z" /></svg><Input aria-label="Search contacts" placeholder="Search your contacts" disabled /></div><div className="dialpad-preview-avatar"><Call24Filled /><span>Preview</span></div><div className="dialpad-title"><strong>Direct PC Calling</strong><span>Coming Soon</span></div><p>Call initiation from desktop is currently under development. Sync &amp; history are live.</p><div className="dialpad-number"><span>Keypad Preview</span><span aria-hidden="true">🔒</span></div><div className="dialpad-grid" aria-label="Keypad preview">{[["1", ""], ["2", "ABC"], ["3", "DEF"], ["4", "GHI"], ["5", "JKL"], ["6", "MNO"], ["7", "PQRS"], ["8", "TUV"], ["9", "WXYZ"], ["*", ""], ["0", "+"], ["#", ""]].map(([key, letters]) => <button type="button" key={key} disabled><strong>{key}</strong><small>{letters || "\u00a0"}</small></button>)}</div><Button className="dialpad-disabled-action" disabled icon={<Prohibited20Regular />} onContextMenu={(event) => openContextMenu(event, [{ label: "Direct PC calling unavailable", onSelect: () => undefined, disabled: true }])}>Calling In Development</Button><div className="dialpad-notice"><span>i</span><p>Direct PC dialing is under active development. You can currently browse synced call history from <strong>{phoneName}</strong>.</p></div></section>
    </div>
  </section></div>;
}

function ActivityList({ styles, events, limit = 8, onClearEvent }: { styles: ReturnType<typeof useStyles>; events: EchoEvent[]; limit?: number; onClearEvent: (event: EchoEvent) => void }) {
  const { open: openContextMenu } = useContextMenu();
  const recentEvents = events.filter(isRecentActivityEvent).slice(0, limit);
  return <div className={styles.activity}>{recentEvents.map((event, index) => { const item = activityItem(event); const Icon = item.icon; return <div className={styles.activityRow} key={`${event.message}-${event.received_at ?? index}`} onContextMenu={(contextEvent) => openContextMenu(contextEvent, [{ label: "Copy activity", onSelect: () => void navigator.clipboard?.writeText(`${item.title}: ${item.detail}`) }])}><div className={styles.activityIcon}><Icon /></div><div className={styles.activityCopy}><span className={styles.activityTitle}>{item.title}</span><span className={styles.activityDetail}>{item.detail}</span></div><span className={styles.activityTime}>{formatRelativeTime(event.received_at)}</span><Button appearance="subtle" size="small" className="activity-clear-button" icon={<Dismiss24Regular />} aria-label="Clear activity" title="Clear activity" onContextMenu={(contextEvent) => { contextEvent.stopPropagation(); openContextMenu(contextEvent, [{ label: "Clear activity", onSelect: () => onClearEvent(event) }]); }} onClick={() => onClearEvent(event)} /></div>; })}{recentEvents.length === 0 && <Caption1 className={styles.muted}>Nothing new</Caption1>}</div>;
}

const RECENT_ACTIVITY_KINDS = new Set([
  "sms-threads",
  "sms-messages",
  "sms-received",
  "call-log",
  "call-log-entry",
  "transfer-started",
  "transfer-complete",
  "transfer-failed",
  "pairing-required",
  "pairing-confirmed",
  "pairing-rejected",
  "connected",
  "disconnected",
  "state-changed",
  "error",
  "quick-action-result",
]);

function isRecentActivityEvent(event: EchoEvent) {
  return RECENT_ACTIVITY_KINDS.has(event.kind);
}

function RecentNotifications({ styles, notifications, connected, onError, onRemove, onClear }: { styles: ReturnType<typeof useStyles>; notifications: NotificationData[]; connected: boolean; onError: (message: string) => void; onRemove: (id: string) => void; onClear: () => void }) {
  const { open: openContextMenu } = useContextMenu();
  const [clearing, setClearing] = useState(false);
  const [scrolling, setScrolling] = useState(false);
  const scrollIdleTimer = useRef<number | undefined>(undefined);
  useEffect(() => () => {
    if (scrollIdleTimer.current !== undefined) window.clearTimeout(scrollIdleTimer.current);
  }, []);
  function showScrollbar() {
    setScrolling(true);
    if (scrollIdleTimer.current !== undefined) window.clearTimeout(scrollIdleTimer.current);
    scrollIdleTimer.current = window.setTimeout(() => setScrolling(false), 700);
  }
  async function clearAll() {
    setClearing(true);
    try { await invoke("clear_notifications"); onClear(); } catch (reason) { onError(String(reason)); } finally { setClearing(false); }
  }
  return <><div className="notification-section-header"><span className={styles.sectionLabel}>Recent notifications</span>{notifications.length > 0 && <Button appearance="subtle" size="small" disabled={!connected || clearing} onContextMenu={(event) => openContextMenu(event, [{ label: "Clear all notifications", onSelect: () => void clearAll(), disabled: !connected || clearing }])} onClick={() => void clearAll()}>{clearing ? "Clearing…" : "Clear all"}</Button>}</div>{notifications.length === 0 ? <p className={styles.empty}>Nothing new</p> : <div className={`${styles.notificationList} notification-list ${scrolling ? "is-scrolling" : ""}`} onScroll={showScrollbar}>{notifications.map((notification) => <NotificationCard key={notification.id} styles={styles} notification={notification} connected={connected} onError={onError} onRemove={onRemove} />)}</div>}</>;
}

function NotificationCard({ styles, notification, connected, onError, onRemove }: { styles: ReturnType<typeof useStyles>; notification: NotificationData; connected: boolean; onError: (message: string) => void; onRemove: (id: string) => void }) {
  const { open: openContextMenu } = useContextMenu();
  const [reply, setReply] = useState("");
  const [pending, setPending] = useState(false);
  const [messageExpanded, setMessageExpanded] = useState(false);
  const [bodyTruncated, setBodyTruncated] = useState(false);
  const bodyRef = useRef<HTMLSpanElement>(null);
  useEffect(() => {
    if (messageExpanded) {
      setBodyTruncated(false);
      return;
    }
    const body = bodyRef.current;
    if (!body) return;
    const measure = () => setBodyTruncated(body.scrollHeight > body.clientHeight + 1);
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(body);
    return () => observer.disconnect();
  }, [messageExpanded, notification.body]);
  async function run(command: string, args: Record<string, unknown>) {
    setPending(true);
    try { await invoke(command, args); return true; } catch (reason) { onError(String(reason)); return false; } finally { setPending(false); }
  }
  async function sendReply() {
    if (!reply.trim()) return;
    if (await run("reply_notification", { id: notification.id, text: reply })) setReply("");
  }
  async function dismiss() {
    setPending(true);
    try { await invoke("dismiss_notification", { id: notification.id }); onRemove(notification.id); }
    catch (reason) { onError(String(reason)); } finally { setPending(false); }
  }
  return <Card className={`${styles.notificationCard} notification-card`} onContextMenu={(event) => {
    if ((event.target as HTMLElement | null)?.closest("input, textarea, button")) return;
    openContextMenu(event, [{ label: "Copy notification", onSelect: () => void navigator.clipboard?.writeText(`${notification.app_name}: ${notification.title || notification.body}`) }, { label: "Dismiss notification", onSelect: () => void dismiss(), destructive: true, disabled: !connected || pending }]);
  }}>
    <div className={styles.notificationHeader}>
      {notification.app_icon_base64 ? <img className={styles.notificationIcon} src={`data:image/png;base64,${notification.app_icon_base64}`} alt="" /> : <div className={`${styles.notificationIcon} notification-icon-placeholder`} aria-hidden="true">{notification.app_name.slice(0, 1).toUpperCase()}</div>}
      <span className={styles.notificationHeaderText}>{notification.app_name}</span>
      <span className={styles.notificationTime}>{formatTime(notification.timestamp_unix)}</span>
      <Button appearance="subtle" size="small" icon={<Dismiss24Regular />} disabled={!connected || pending} aria-label="Dismiss notification" title="Dismiss notification" onContextMenu={(event) => openContextMenu(event, [{ label: "Dismiss notification", onSelect: () => void dismiss(), destructive: true, disabled: !connected || pending }])} onClick={() => void dismiss()} />
    </div>
    {notification.title && <span className={styles.notificationTitle}>{notification.title}</span>}
    {notification.body && <div className={`notification-body-wrap${messageExpanded ? " is-expanded" : ""}`}><span ref={bodyRef} id={`notification-message-${notification.id}`} className={`${styles.notificationBody} ${messageExpanded ? "notification-body-expanded" : ""}`}>{notification.body}</span>{bodyTruncated && !messageExpanded && <button type="button" className="notification-body-more" aria-label="Show full notification message" aria-controls={`notification-message-${notification.id}`} onContextMenu={(event) => openContextMenu(event, [{ label: "Show full notification", onSelect: () => setMessageExpanded(true) }])} onClick={() => setMessageExpanded(true)}>…</button>}{messageExpanded && <button type="button" className="notification-body-hide" aria-label="Hide full notification message" aria-controls={`notification-message-${notification.id}`} onContextMenu={(event) => openContextMenu(event, [{ label: "Collapse notification", onSelect: () => setMessageExpanded(false) }])} onClick={() => setMessageExpanded(false)}>Hide</button>}</div>}
    {notification.can_reply && <div className={styles.notificationReply}><Input className="notification-reply-input" value={reply} placeholder="Enter a message" disabled={!connected || pending} onChange={(_, data) => setReply(data.value)} onKeyDown={(event) => { if (event.key === "Enter") void sendReply(); }} contentAfter={<Button appearance="transparent" size="small" icon={<Send20Filled />} disabled={!connected || pending || !reply.trim()} aria-label="Send reply" title="Send reply" onContextMenu={(event) => openContextMenu(event, [{ label: "Send reply", onSelect: () => void sendReply(), disabled: !connected || pending || !reply.trim() }])} onClick={() => void sendReply()} />} /></div>}
    {notification.actions.length > 0 && <div className={styles.notificationActions}>{notification.actions.map((action) => <Button key={action.action_id} size="small" appearance="outline" disabled={!connected || pending} onContextMenu={(event) => openContextMenu(event, [{ label: action.title, onSelect: () => void run("execute_notification_action", { id: notification.id, actionId: action.action_id }), disabled: !connected || pending }])} onClick={() => void run("execute_notification_action", { id: notification.id, actionId: action.action_id })}>{action.title}</Button>)}</div>}
  </Card>;
}
function MobileDeviceCard({ device, connected, telemetry, telemetryUpdatedAt, onDisconnect, onConnect, onRemove }: { device: PairedDevice; connected: boolean; telemetry: DeviceTelemetry | null; telemetryUpdatedAt: number | null; onDisconnect: () => Promise<void>; onConnect: (deviceId: string) => Promise<void>; onRemove: (deviceId: string, name: string) => Promise<void> }) {
  const { open: openContextMenu } = useContextMenu();
  const active = connected && device.active;
  const statusLabel = active ? "Connected / Active" : "Disconnected";
  const signalLabel = active ? (telemetry?.wifi_connected ? "Wi-Fi connected" : "Waiting for Wi-Fi") : "Not connected";
  const batteryLabel = active && telemetry ? `${telemetry.battery_level}%${telemetry.is_charging ? " · Charging" : ""}` : "Battery unavailable";
  return <div className="settings-surface device-settings-card" onContextMenu={(event) => {
    if ((event.target as HTMLElement | null)?.closest("button")) return;
    openContextMenu(event, [{ label: "Copy device name", onSelect: () => void navigator.clipboard?.writeText(device.name) }, { label: active ? "Disconnect device" : "Connect device", onSelect: () => void (active ? onDisconnect() : onConnect(device.deviceId)) }, { label: "Remove device", onSelect: () => void onRemove(device.deviceId, device.name), destructive: true }]);
  }}><div className="settings-device-copy"><div className="settings-device-icon"><Smartphone /></div><div><div className="settings-device-name"><strong>{device.name}</strong><span className={active ? "device-active" : ""}><i />{statusLabel}</span></div><div className="settings-device-meta"><span><Wifi />{signalLabel}</span><span>{active && telemetry?.is_charging ? <BatteryCharging /> : <Battery124Regular />}{batteryLabel}</span><span>◷ {active ? formatSyncAge(telemetryUpdatedAt) : "Not synced"}</span></div></div></div><div className="settings-device-actions"><Button appearance="outline" size="small" onContextMenu={(event) => openContextMenu(event, [{ label: active ? "Disconnect device" : "Connect device", onSelect: () => void (active ? onDisconnect() : onConnect(device.deviceId)) }])} onClick={() => void (active ? onDisconnect() : onConnect(device.deviceId))}>{active ? "Disconnect" : "Connect"}</Button><Button appearance="outline" size="small" className="danger-button" onContextMenu={(event) => openContextMenu(event, [{ label: "Remove device", onSelect: () => void onRemove(device.deviceId, device.name), destructive: true }])} onClick={() => void onRemove(device.deviceId, device.name)}>Remove Device</Button></div></div>;
}

function SettingsView({ styles, status, events, connected, phoneName, telemetry, telemetryUpdatedAt, clipboardSync, setClipboardSync, onDisconnect, onConnect, pairingQr, desktopSettings, updateSettings }: { styles: ReturnType<typeof useStyles>; status: Status | null; events: EchoEvent[]; connected: boolean; phoneName: string; telemetry: DeviceTelemetry | null; telemetryUpdatedAt: number | null; clipboardSync: boolean; setClipboardSync: (enabled: boolean) => void; onDisconnect: () => Promise<void>; onConnect: (deviceId: string) => Promise<void>; pairingQr: PairingQr | null; desktopSettings: DesktopSettings; updateSettings: (patch: Partial<DesktopSettings>) => Promise<void> }) {
  const { open: openContextMenu } = useContextMenu();
  const [showQr, setShowQr] = useState(false);
  const [, setSyncClock] = useState(0);
  const [aboutDocument, setAboutDocument] = useState<AboutDocument | null>(null);
  const [troubleshootingGuide, setTroubleshootingGuide] = useState<TroubleshootingGuideId | null>(null);
  const [feedbackOpen, setFeedbackOpen] = useState(false);
  const [appVersion, setAppVersion] = useState<string | null>(null);
  const [deviceAction, setDeviceAction] = useState<string | null>(null);
  const [cliAction, setCliAction] = useState<string | null>(null);
  const [cliStatus, setCliStatus] = useState<CliStatus | null>(null);
  const [pairedDevices, setPairedDevices] = useState<PairedDevice[]>([]);
  const [selectedDeviceId, setSelectedDeviceId] = useState<string | null>(null);
  async function openDiscordInvite() {
    try {
      await invoke("open_discord_invite");
    } catch (error) {
      console.error("Could not open the Echo Discord invite", error);
      window.open(discordInviteUrl, "_blank", "noopener,noreferrer");
    }
  }
  async function repairCliPath() {
    try {
      const status = await invoke<CliStatus>("repair_cli_path");
      setCliStatus(status);
      setCliAction(status.installed ? "CLI is ready. Open a new terminal to use PATH changes." : "CLI was not found.");
    } catch (error) {
      setCliAction(String(error));
    }
  }
  async function openCliDocs() {
    try {
      await invoke("open_cli_docs");
    } catch (error) {
      console.error("Could not open Echo CLI documentation", error);
      window.open("https://github.com/EmmyAkine/Echo/blob/main/crates/desktop-cli/README.md", "_blank", "noopener,noreferrer");
    }
  }
  async function copyCliExamples() {
    const examples = [
      "echo-cli --status",
      "echo-cli --list \"/storage/emulated/0\"",
      "echo-cli --push \"C:\\path\\to\\file.jpg\"",
      "echo-cli --pull \"/storage/emulated/0/file.jpg\"",
    ].join("\n");
    try {
      await navigator.clipboard.writeText(examples);
      setCliAction("CLI examples copied to the clipboard.");
    } catch (error) {
      setCliAction(`Could not copy CLI examples: ${String(error)}`);
    }
  }
  useEffect(() => {
    const timer = window.setInterval(() => setSyncClock(Date.now()), 1000);
    return () => window.clearInterval(timer);
  }, []);
  useEffect(() => {
    let active = true;
    void getVersion().then((version) => { if (active) setAppVersion(version); }).catch(() => { if (active) setAppVersion(null); });
    return () => { active = false; };
  }, []);
  useEffect(() => {
    let active = true;
    void invoke<CliStatus>("cli_status").then((status) => { if (active) setCliStatus(status); }).catch(() => { if (active) setCliStatus(null); });
    return () => { active = false; };
  }, []);
  useEffect(() => {
    let active = true;
    void invoke<PairedDevice[]>("paired_devices").then((devices) => {
      if (!active) return;
      setPairedDevices(devices);
      setSelectedDeviceId((current) => current && devices.some((device) => device.deviceId === current) ? current : (devices.find((device) => device.active) ?? devices[0])?.deviceId ?? null);
    }).catch(() => { if (active) setPairedDevices([]); });
    return () => { active = false; };
  }, [connected, phoneName]);
  const fallbackFeatures: DeviceFeatures = { notificationsSync: desktopSettings.notificationsSync, messages: desktopSettings.messages, calls: desktopSettings.calls, files: desktopSettings.files, clipboardSync, audio: desktopSettings.audio };
  const fallbackDevice: PairedDevice = { deviceId: status?.device_id ?? "active-device", name: phoneName, active: connected };
  const selectedDevice = pairedDevices.find((device) => device.deviceId === selectedDeviceId) ?? (pairedDevices.length === 0 ? fallbackDevice : undefined);
  const selectedFeatures = selectedDevice ? desktopSettings.deviceFeatures[selectedDevice.deviceId] ?? fallbackFeatures : fallbackFeatures;
  const setFeature = (feature: keyof DeviceFeatures, enabled: boolean) => {
    if (!selectedDevice) return;
    const nextFeatures = { ...selectedFeatures, [feature]: enabled };
    const deviceFeatures = { ...desktopSettings.deviceFeatures, [selectedDevice.deviceId]: nextFeatures };
    const patch: Partial<DesktopSettings> = { deviceFeatures };
    if (selectedDevice.active) Object.assign(patch, { notificationsSync: nextFeatures.notificationsSync, messages: nextFeatures.messages, calls: nextFeatures.calls, files: nextFeatures.files, audio: nextFeatures.audio });
    if (feature === "clipboardSync" && selectedDevice.active) setClipboardSync(enabled);
    void updateSettings(patch);
  };
  async function refreshPairedDevices() {
    const devices = await invoke<PairedDevice[]>("paired_devices");
    setPairedDevices(devices);
    setSelectedDeviceId((current) => current && devices.some((device) => device.deviceId === current) ? current : (devices.find((device) => device.active) ?? devices[0])?.deviceId ?? null);
  }
  async function removeDevice(targetDeviceId: string, name: string) {
    if (!window.confirm(`Remove ${name} from Echo? You will need to pair it again before it can reconnect.`)) return;
    try {
      if (connected && pairedDevices.some((device) => device.deviceId === targetDeviceId && device.active)) await onDisconnect();
      setDeviceAction(await invoke<string>("remove_connected_device", { deviceId: targetDeviceId }));
      await refreshPairedDevices();
    } catch (reason) {
      setDeviceAction(String(reason));
    }
  }

  return <div className="tab-scroll"><section className={`${styles.panel} settings-design`}>
    <h2 className={styles.panelTitle}>Settings</h2>
    <Text className={styles.muted}>Control how this PC identifies itself and how Echo shares information with your phone.</Text>
    <section className="settings-design-section">
      <div className="settings-section-heading"><SlidersHorizontal /><h3>General</h3></div>
      <div className="settings-subsection"><h4>Notifications</h4><div className="settings-surface">
        <SettingControl title="Desktop Notifications" description="Show banner for incoming calls and texts."><Switch checked={desktopSettings.desktopNotifications} onChange={(_, data) => void updateSettings({ desktopNotifications: data.checked })} /></SettingControl>
        <SettingControl title="Notification Sound" description="Select ringtone and audio alert tone for events."><div className="settings-select-wrap"><select className="settings-select" value={desktopSettings.notificationSound} onChange={(event) => void updateSettings({ notificationSound: event.target.value })}><option>Windows Default / Subdued Chime</option><option>Soft Echo Pulse</option><option>Minimalist Click</option><option>None (Mute)</option></select><ChevronDown aria-hidden="true" /></div></SettingControl>
        <SettingControl title="Privacy mode" description="Hide notification contents when PC is locked."><Switch checked={desktopSettings.privacyMode} onChange={(_, data) => void updateSettings({ privacyMode: data.checked })} /></SettingControl>
      </div></div>
      <div className="settings-subsection"><h4>System</h4><div className="settings-surface">
        <SettingControl title="Launch Echo on Windows startup" description="Runs minimized in the system tray."><Switch checked={desktopSettings.launchOnStartup} onChange={(_, data) => void updateSettings({ launchOnStartup: data.checked })} /></SettingControl>
        <SettingControl title="App Theme" description="Select your preferred desktop appearance."><div className="theme-choice" role="radiogroup" aria-label="App theme">{(["Dark", "Light", "System"] as const).map((option) => <button key={option} type="button" role="radio" aria-checked={desktopSettings.theme === option} className={desktopSettings.theme === option ? "selected" : undefined} onContextMenu={(event) => openContextMenu(event, [{ label: `Use ${option} theme`, onSelect: () => void updateSettings({ theme: option }) }])} onClick={() => void updateSettings({ theme: option })}>{option}</button>)}</div></SettingControl>
      </div></div>
      <div className="settings-subsection"><h4>About</h4><div className="settings-surface about-surface">
        <div className="about-summary"><img className="about-logo" src={echoLogo} alt="Echo" /><div><div className="about-title"><strong>Echo</strong><code>{appVersion ? `v${appVersion}` : "Version unavailable"}</code></div><p>Your devices, quietly connected.</p></div><div className="about-actions"><button type="button" className="release-notes" onContextMenu={(event) => openContextMenu(event, [{ label: "Open release notes", onSelect: () => setAboutDocument("release_notes") }])} onClick={() => setAboutDocument("release_notes")}>Release notes</button></div></div>
        <div className="about-links"><button type="button" onContextMenu={(event) => openContextMenu(event, [{ label: "Open licence terms", onSelect: () => setAboutDocument("licence") }])} onClick={() => setAboutDocument("licence")}><Feather />Echo Software Licence Terms <ChevronRight /></button><button type="button" onContextMenu={(event) => openContextMenu(event, [{ label: "Open services agreement", onSelect: () => setAboutDocument("services") }])} onClick={() => setAboutDocument("services")}><FileText />Services Agreement <ChevronRight /></button><button type="button" onContextMenu={(event) => openContextMenu(event, [{ label: "Open privacy statement", onSelect: () => setAboutDocument("privacy") }])} onClick={() => setAboutDocument("privacy")}><Shield />Privacy Statement <ChevronRight /></button><button type="button" onContextMenu={(event) => openContextMenu(event, [{ label: "Open third-party notices", onSelect: () => setAboutDocument("notices") }])} onClick={() => setAboutDocument("notices")}><Package />Third-Party Notices &amp; Open Source <ChevronRight /></button></div>
      </div></div>
    </section>
    <section className="settings-design-section">
      <div className="settings-section-heading settings-heading-action"><div><MonitorSmartphone /><h3>Mobile Devices</h3></div><Button appearance="primary" size="small" icon={<Plus />} onContextMenu={(event) => openContextMenu(event, [{ label: "Pair another device", onSelect: () => setShowQr((visible) => !visible) }])} onClick={() => setShowQr((visible) => !visible)}>Pair another device</Button></div>
      {pairedDevices.length > 0 ? pairedDevices.map((device) => <MobileDeviceCard key={device.deviceId} device={device} connected={connected} telemetry={telemetry} telemetryUpdatedAt={telemetryUpdatedAt} onDisconnect={onDisconnect} onConnect={onConnect} onRemove={removeDevice} />) : <div className="settings-surface device-settings-empty">No paired devices. Pair a phone to get started.</div>}
      {deviceAction && <p className="settings-device-feedback">{deviceAction}</p>}
      <div className="secondary-device-row"><div><span className="secondary-device-icon"><QrCode /></span><div><strong>Add a secondary phone or tablet</strong><small>Scan a quick QR code with the Echo mobile app to instantly link another device.</small></div></div><Button appearance="outline" size="small" onContextMenu={(event) => openContextMenu(event, [{ label: "Pair with QR code", onSelect: () => setShowQr((visible) => !visible) }])} onClick={() => setShowQr((visible) => !visible)}>Pair with QR code</Button></div>
    </section>
    <section className="settings-design-section">
      <div className="settings-section-heading settings-features-heading"><div><Code2 /><h3>Features</h3></div><label className="settings-device-scope"><span>Settings apply to:</span><select value={selectedDevice?.deviceId ?? ""} aria-label="Settings apply to device" onChange={(event) => setSelectedDeviceId(event.target.value)}>{pairedDevices.length > 0 ? pairedDevices.map((device) => <option key={device.deviceId} value={device.deviceId}>{device.name}{device.active ? " (Active)" : ""}</option>) : <option value={fallbackDevice.deviceId}>{fallbackDevice.name}{connected ? " (Active)" : ""}</option>}</select><ChevronDown aria-hidden="true" /></label></div>
      <div className="settings-surface feature-surface">
        <FeatureControl title="Notifications Sync" description="Mirror phone notifications to PC with quick reply support." checked={selectedFeatures.notificationsSync} onChange={(checked) => setFeature("notificationsSync", checked)} />
        <FeatureControl title="Messages" description="SMS sync and desktop reply capabilities." checked={selectedFeatures.messages} onChange={(checked) => setFeature("messages", checked)} />
        <FeatureControl title="Call History" description="Read-only call logs and incoming call alerts." checked={selectedFeatures.calls} onChange={(checked) => setFeature("calls", checked)} />
        <FeatureControl title="File Access & Transfers" description="Browse phone files and receive incoming transfers." checked={selectedFeatures.files} onChange={(checked) => setFeature("files", checked)} />
        <FeatureControl title="Clipboard Sync" description="Instant bidirectional clipboard sharing." checked={selectedFeatures.clipboardSync} onChange={(checked) => setFeature("clipboardSync", checked)} />
        <FeatureControl title="Audio & Media Player" description="Control phone playback and media routing." checked={selectedFeatures.audio} onChange={(checked) => setFeature("audio", checked)} />
        <SettingControl title="Received Files Location" description="Destination folder for transfers and shared media."><div className="settings-file-location"><input className="settings-path" type="text" readOnly value={desktopSettings.receivedFilesLocation ?? "Default: Downloads\\Echo Phone Downloads"} aria-label="Received files location" /><Button appearance="outline" size="small" onContextMenu={(event) => openContextMenu(event, [{ label: "Choose received files folder", onSelect: () => void open({ directory: true, multiple: false }).then((path) => { if (typeof path === "string") return updateSettings({ receivedFilesLocation: path }); }).catch(() => undefined) }])} onClick={() => void open({ directory: true, multiple: false }).then((path) => { if (typeof path === "string") return updateSettings({ receivedFilesLocation: path }); }).catch(() => undefined)}>Browse…</Button></div></SettingControl>
      </div>
    </section>
    <section className="settings-design-section cli-settings-section">
      <div className="settings-section-heading"><div><Code2 /><h3>Command line</h3></div></div>
      <div className="settings-surface cli-settings-surface">
        <div className="cli-settings-summary">
          <div className="cli-settings-copy"><strong>Echo CLI</strong><small>Run status checks, file transfers, notifications, and transfer controls from a terminal.</small></div>
          <span className={`cli-status-pill${cliStatus?.installed ? " is-ready" : ""}`} title={cliStatus?.path ?? undefined}>{cliStatus === null ? "Checking…" : cliStatus.installed ? "Available" : "Not found"}</span>
        </div>
        <SettingControl title="Allow local CLI control" description="Allow authenticated local command-line clients to send commands through Echo."><Switch checked={desktopSettings.cliControlEnabled} onChange={(_, data) => void updateSettings({ cliControlEnabled: data.checked })} /></SettingControl>
        <div className="cli-settings-actions">
          <Button appearance="outline" className="cli-action-button" size="small" onContextMenu={(event) => openContextMenu(event, [{ label: "Install or repair CLI", onSelect: () => void repairCliPath() }])} onClick={() => void repairCliPath()}>Install / repair CLI</Button>
          <Button appearance="outline" className="cli-action-button" size="small" onContextMenu={(event) => openContextMenu(event, [{ label: "Open CLI documentation", onSelect: () => void openCliDocs() }])} onClick={() => void openCliDocs()}>Open CLI docs</Button>
          <Button appearance="outline" className="cli-action-button" size="small" onContextMenu={(event) => openContextMenu(event, [{ label: "Copy CLI examples", onSelect: () => void copyCliExamples() }])} onClick={() => void copyCliExamples()}>Copy examples</Button>
        </div>
        {cliAction && <p className="cli-settings-feedback">{cliAction}</p>}
      </div>
    </section>
    <section className="settings-design-section settings-support-section">
      <div className="settings-section-heading"><CircleHelp /><h3>Help &amp; Support</h3></div>
      <p className="settings-support-caption">Self-help diagnostics, troubleshooting guides, and direct feedback.</p>
      <div className="feedback-card"><div className="feedback-icon"><MessageSquarePlus /></div><div className="feedback-copy"><div><strong>Send Feedback &amp; Diagnostics</strong></div><p>Report a bug, submit telemetry logs, or recommend a feature directly to the Echo desktop engineering team.</p></div><Button appearance="primary" size="small" icon={<LucideSend />} onContextMenu={(event) => openContextMenu(event, [{ label: "Open feedback form", onSelect: () => setFeedbackOpen(true) }])} onClick={() => setFeedbackOpen(true)}>Send Feedback</Button><Button appearance="outline" size="small" icon={<DiscordMark />} onContextMenu={(event) => openContextMenu(event, [{ label: "Open Discord", onSelect: () => void openDiscordInvite() }])} onClick={() => void openDiscordInvite()}>Discord</Button></div>
      <div className="troubleshooting-label"><span>Interactive troubleshooting guides</span><small>Click any topic to view diagnosis and next steps</small></div>
      <div className="troubleshooting-list">{troubleshootingGuides.map((guide) => {
        const GuideIcon = guide.Icon;
        return <button type="button" key={guide.id} onContextMenu={(event) => openContextMenu(event, [{ label: "Open guide", onSelect: () => setTroubleshootingGuide(guide.id) }])} onClick={() => setTroubleshootingGuide(guide.id)}><span className="guide-icon"><GuideIcon /></span><span><strong>{guide.title} <em className="guide-tag">{guide.tag}</em></strong><small>{guide.detail}</small></span><em className="open-guide">Open Guide <ChevronRight /></em></button>;
      })}</div>
    </section>
    {showQr && <PairingQrDialog qr={pairingQr} onClose={() => setShowQr(false)} />}
    {aboutDocument && <AboutDocumentDialog document={aboutDocument} onClose={() => setAboutDocument(null)} />}
    {troubleshootingGuide && <TroubleshootingGuideDialog guide={troubleshootingGuidesById[troubleshootingGuide]} onClose={() => setTroubleshootingGuide(null)} />}
    {feedbackOpen && <FeedbackDialog status={status} events={events} connected={connected} phoneName={phoneName} telemetry={telemetry} clipboardSync={clipboardSync} desktopSettings={desktopSettings} appVersion={appVersion} onClose={() => setFeedbackOpen(false)} />}
  </section></div>;
}

function SettingControl({ title, description, children }: { title: string; description: string; children: ReactNode }) {
  return <div className="settings-control"><div><strong>{title}</strong><small>{description}</small></div>{children}</div>;
}

function DiscordMark() {
  return <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true"><path d="M7.1 7.5a12.5 12.5 0 0 1 9.8 0c1.2 1.8 1.8 3.9 1.7 6.1a11.6 11.6 0 0 1-3.1 1.6l-.8-1.1a8.2 8.2 0 0 1-5.6 0l-.8 1.1a11.6 11.6 0 0 1-3.1-1.6c-.1-2.2.5-4.3 1.9-6.1Z" /><path d="M9.3 11.4h.01M14.7 11.4h.01" strokeWidth="2.5" /><path d="M9.4 14.4c1.6.7 3.6.7 5.2 0" /></svg>;
}

function FeatureControl({ title, description, checked, onChange }: { title: string; description: string; checked: boolean; onChange: (checked: boolean) => void }) {
  return <SettingControl title={title} description={description}><Switch checked={checked} onChange={(_, data) => onChange(data.checked)} /></SettingControl>;
}

function activityItem(event: EchoEvent) {
  if (event.kind === "sms-threads") return { icon: Chat24Regular, title: "Messages updated", detail: event.message };
  if (event.kind === "sms-messages") return { icon: Chat24Regular, title: "Conversation loaded", detail: event.message };
  if (event.kind === "sms-received") return { icon: Chat24Regular, title: "New SMS received", detail: "A new message arrived on Echo Phone." };
  if (event.kind === "call-log") return { icon: Call24Regular, title: "Call history updated", detail: event.message };
  if (event.kind === "call-log-entry") return { icon: Call24Regular, title: "New call recorded", detail: "A new call entry arrived from Echo Phone." };
  if (event.kind === "transfer-started") return { icon: ArrowSync20Regular, title: "File transfer started", detail: event.message };
  if (event.kind === "transfer-complete") return { icon: DocumentFolder24Regular, title: "File transfer completed", detail: event.message };
  if (event.kind === "transfer-failed") return { icon: DismissCircle24Regular, title: "File transfer failed", detail: event.message };
  if (event.kind === "pairing-required") return { icon: DismissCircle24Regular, title: "New device pairing request", detail: "Confirmation is required on both devices." };
  if (event.kind === "pairing-confirmed") return { icon: Chat24Regular, title: "Device paired", detail: "Echo Phone is now trusted." };
  if (event.kind === "pairing-rejected") return { icon: DismissCircle24Regular, title: "Pairing rejected", detail: "The pairing request was declined." };
  if (event.kind === "connected") return { icon: ChartMultiple24Regular, title: "Device connected", detail: "Echo Phone is now connected." };
  if (event.kind === "disconnected") return { icon: Dismiss24Regular, title: "Device disconnected", detail: event.message };
  if (event.kind === "state-changed") return { icon: ChartMultiple24Regular, title: "Connection updated", detail: event.state ?? "Connection state changed." };
  if (event.kind === "error") return { icon: DismissCircle24Regular, title: "Remote operation failed", detail: event.message };
  if (event.kind === "quick-action-result") return { icon: Zap, title: event.action_success === false ? "Action failed" : "Action completed", detail: event.message };
  return { icon: Chat24Regular, title: "Echo activity", detail: event.message.replace(/^.*?\}\s*/, "") || "An event was received." };
}

createRoot(document.getElementById("root")!).render(<StrictMode><AppErrorBoundary><App /></AppErrorBoundary></StrictMode>);
