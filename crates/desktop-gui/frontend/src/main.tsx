import { StrictMode, useEffect, useRef, useState, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { open } from "@tauri-apps/plugin-dialog";
import QRCode from "qrcode";
import {
  ArrowDownload24Regular,
  ArrowLeft24Regular,
  ArrowSync20Regular,
  Add24Regular,
  Battery524Regular,
  BatteryCharge20Regular,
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
  MoreHorizontal24Regular,
  MusicNote220Regular,
  Pause24Regular,
  Play24Regular,
  QuestionCircle24Regular,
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
} from "@fluentui/react-components";
import "./styles.css";

type View = "overview" | "files" | "messages" | "calls" | "activity" | "settings" | "help";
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
type QuickAction = "toggle_do_not_disturb" | "cycle_sound_profile" | "toggle_media_controls" | "find_my_phone";
type QuickActionResult = { action: QuickAction; success: boolean; message: string };
type CallLogEntry = { number: string; contact_name?: string | null; timestamp_unix: number; duration_seconds: number; direction: "incoming" | "outgoing" | "missed" };
type NotificationAction = { action_id: string; title: string };
type NotificationData = { id: string; package_name: string; app_name: string; title: string; body: string; timestamp_unix: number; app_icon_base64?: string | null; can_reply: boolean; actions: NotificationAction[] };
type EchoEvent = {
  kind: string;
  message: string;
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
};

const tabs: { id: View; label: string; icon: typeof Home24Regular }[] = [
  { id: "overview", label: "Overview", icon: Home24Regular },
  { id: "files", label: "Files", icon: Folder24Regular },
  { id: "messages", label: "Messages", icon: Chat24Regular },
  { id: "calls", label: "Calls", icon: Call24Regular },
  { id: "activity", label: "Activity", icon: ChartMultiple24Regular },
];

const useStyles = makeStyles({
  app: { display: "flex", height: "100vh", minWidth: "980px", overflow: "hidden", backgroundColor: "#1c1c1c", color: "#f0f0f0" },
  sidebar: { width: "340px", height: "100vh", minHeight: 0, flexShrink: 0, display: "flex", flexDirection: "column", padding: "28px 28px 20px", overflow: "hidden", backgroundColor: "#202020", borderRight: "1px solid #2e2e2e" },
  brand: { marginBottom: "4px", fontSize: "24px", fontWeight: 600 },
  tagline: { color: "#737373" },
  device: { marginTop: "22px", padding: "14px", flexShrink: 0, backgroundColor: "#252525", border: "1px solid #2e2e2e", borderRadius: "8px" },
  deviceHeader: { display: "flex", alignItems: "center", gap: "12px" },
  deviceAvatar: { width: "44px", height: "44px", display: "grid", placeItems: "center", borderRadius: "50%", color: "#3ecf6e", backgroundColor: "#2a2a2a" },
  deviceName: { fontSize: "16px", fontWeight: 600 },
  deviceState: { display: "flex", alignItems: "center", gap: "6px", marginTop: "3px", color: "#3ecf6e", fontSize: "13px" },
  notifications: { display: "flex", flexDirection: "column", minHeight: 0, flex: 1, marginTop: "18px", overflow: "hidden" },
  sectionLabel: { color: "#737373", fontSize: "11px", letterSpacing: "0.04em", textTransform: "uppercase" },
  empty: { marginTop: "18px", color: "#737373", fontSize: "14px" },
  sidebarFooter: { display: "flex", flexDirection: "column", gap: "2px", marginTop: "auto" },
  footerButton: { justifyContent: "flex-start", color: "#c0c0c0" },
  workspace: { flex: 1, minWidth: 0, minHeight: 0, display: "flex", flexDirection: "column", overflow: "hidden", backgroundColor: "#1c1c1c" },
  tabs: { display: "flex", alignItems: "stretch", height: "62px", padding: "0 34px", borderBottom: "1px solid #2e2e2e" },
  tab: { display: "flex", alignItems: "center", gap: "8px", marginRight: "10px", padding: "0 16px", color: "#737373", border: 0, borderBottom: "2px solid transparent", background: "transparent", cursor: "pointer" },
  tabActive: { color: "#3ecf6e", borderBottomColor: "#3ecf6e" },
  content: { width: "100%", height: "100%", maxWidth: "1100px", minHeight: 0, flex: 1, display: "flex", flexDirection: "column", overflow: "hidden", margin: "0 auto", padding: "8px 40px 0" },
  hero: { display: "flex", flexDirection: "column", alignItems: "center", justifyContent: "center", minHeight: "420px", padding: "42px 20px 20px", textAlign: "center" },
  heroTitle: { marginTop: "30px", marginBottom: "10px", fontSize: "24px", fontWeight: 600 },
  heroText: { maxWidth: "340px", color: "#737373", lineHeight: 1.625 },
  primaryAction: { marginTop: "30px", height: "44px", padding: "0 40px", backgroundColor: "#3ecf6e", color: "#0e1a12" },
  section: { marginTop: "4px", paddingTop: "26px", borderTop: "1px solid #2e2e2e" },
  sectionTitle: { marginBottom: "6px", fontSize: "16px", fontWeight: 600 },
  muted: { color: "#737373" },
  activity: { display: "flex", flexDirection: "column", marginTop: "14px" },
  activityRow: { display: "flex", alignItems: "center", gap: "16px", minHeight: "74px", padding: "14px 0", borderBottom: "1px solid #2e2e2e" },
  activityIcon: { width: "36px", height: "36px", display: "grid", placeItems: "center", flexShrink: 0, color: "#3ecf6e", backgroundColor: "#2a2a2a", borderRadius: "6px" },
  activityCopy: { flex: 1, minWidth: 0 },
  activityTitle: { display: "block", color: "#f0f0f0", fontSize: "14px", fontWeight: 500 },
  activityDetail: { display: "block", marginTop: "2px", color: "#737373", fontSize: "12px" },
  activityTime: { flexShrink: 0, color: "#737373", fontSize: "12px" },
  notificationList: { minHeight: 0, display: "flex", flexDirection: "column", gap: "8px", overflowY: "auto", marginTop: "12px", paddingRight: "2px" },
  notificationItem: { padding: "8px 0", borderBottom: "1px solid #2e2e2e" },
  notificationTitle: { display: "block", color: "#c0c0c0", fontSize: "13px", fontWeight: 500, overflowWrap: "anywhere" },
  notificationBody: { display: "block", marginTop: "2px", color: "#8f8f8f", fontSize: "12px", lineHeight: 1.4, whiteSpace: "pre-wrap", overflowWrap: "anywhere" },
  notificationCard: { display: "flex", flexDirection: "column", flexShrink: 0, gap: "7px", padding: "10px", backgroundColor: "#252525", border: "1px solid #303030", borderRadius: "6px" },
  notificationHeader: { display: "flex", alignItems: "center", gap: "8px" },
  notificationIcon: { width: "20px", height: "20px", flexShrink: 0, borderRadius: "4px" },
  notificationHeaderText: { flex: 1, minWidth: 0, color: "#cfcfcf", fontSize: "12px", fontWeight: 600, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" },
  notificationTime: { color: "#737373", fontSize: "10px" },
  notificationActions: { display: "flex", flexWrap: "wrap", gap: "6px" },
  notificationReply: { display: "flex", gap: "6px", alignItems: "center" },
  panel: { padding: "28px", backgroundColor: "#202020", border: "1px solid #2e2e2e", borderRadius: "8px" },
  panelTitle: { marginBottom: "12px", fontSize: "24px", fontWeight: 600 },
});

function App() {
  const styles = useStyles();
  const [view, setView] = useState<View>("overview");
  const [status, setStatus] = useState<Status | null>(null);
  const [events, setEvents] = useState<EchoEvent[]>([]);
  const [notifications, setNotifications] = useState<NotificationData[]>([]);
  const [pairing, setPairing] = useState<EchoEvent | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [telemetry, setTelemetry] = useState<DeviceTelemetry | null>(null);
  const [actionMessage, setActionMessage] = useState<string | null>(null);
  const [pairingQr, setPairingQr] = useState<PairingQr | null>(null);
  const [clipboardSync, setClipboardSyncState] = useState(
    () => window.localStorage.getItem("echo.clipboardSync") === "true",
  );
  const [clipboardSyncReady, setClipboardSyncReady] = useState(false);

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
    let unlisten: (() => void) | undefined;
    let unlistenTelemetry: (() => void) | undefined;
    let unlistenAction: (() => void) | undefined;
    let cancelled = false;
    void listen<DeviceTelemetry>("echo://device-telemetry", (event) => {
      setTelemetry(event.payload);
    }).then((cleanup) => {
      if (cancelled) cleanup(); else unlistenTelemetry = cleanup;
    });
    void listen<QuickActionResult>("echo://quick-action-result", (event) => {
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
      setEvents((current) => [event.payload, ...current].slice(0, 80));
      if (event.payload.kind === "notification-posted" && event.payload.notification_id) {
        const incoming: NotificationData = {
          id: event.payload.notification_id,
          package_name: event.payload.package_name ?? "",
          app_name: event.payload.app_name ?? event.payload.package_name ?? "Notification",
          title: event.payload.title ?? "",
          body: event.payload.body ?? "",
          timestamp_unix: event.payload.timestamp_unix ?? 0,
          app_icon_base64: event.payload.app_icon_base64,
          can_reply: event.payload.can_reply ?? false,
          actions: event.payload.notification_actions ?? [],
        };
        setNotifications((current) => newestNotificationsFirst([incoming, ...current.filter((item) => item.id !== incoming.id)]));
      }
      if (event.payload.kind === "notification-dismissed" && event.payload.notification_id) {
        setNotifications((current) => current.filter((item) => item.id !== event.payload.notification_id));
      }
      if (event.payload.kind === "notification-sync" && event.payload.notifications) {
        setNotifications(newestNotificationsFirst(event.payload.notifications));
      }
      if (event.payload.kind === "error" && !event.payload.path) setError(event.payload.message);
      if (event.payload.kind === "pairing-required") setPairing(event.payload);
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
    try { await invoke(action); setPairing(null); } catch (reason) { setError(String(reason)); }
  }

  const connected = status?.state === "Connected";
  const deviceId = status?.device_id.slice(0, 8) ?? "...";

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
    try {
      await invoke("trigger_quick_action", { action });
    } catch (reason) {
      setError(String(reason));
    }
  }

  return (
    <FluentProvider theme={webDarkTheme} className={styles.app}>
      <aside className={styles.sidebar}>
        <Title1 className={styles.brand}>Echo</Title1>
        <Caption1 className={styles.tagline}>Your devices, quietly connected.</Caption1>
        <DeviceStatusCard
          styles={styles}
          connected={connected}
          state={status?.state ?? "Starting"}
          telemetry={telemetry}
          actionMessage={actionMessage}
          onRestart={() => void invoke<string>("restart_connection")
            .then(() => setError(null))
            .catch((reason) => setError(String(reason)))}
          onAction={(action) => void runQuickAction(action)}
        />
        <section className={styles.notifications}><RecentNotifications styles={styles} notifications={notifications} connected={connected} onError={setError} onRemove={(id) => setNotifications((current) => current.filter((item) => item.id !== id))} onClear={() => setNotifications([])} /></section>
        <div className={styles.sidebarFooter}>
          <Button appearance="subtle" icon={<Settings24Regular />} className={styles.footerButton} onClick={() => setView("settings")}>Settings</Button>
          <Button appearance="subtle" icon={<QuestionCircle24Regular />} className={styles.footerButton} onClick={() => setView("help")}>Help &amp; Support</Button>
        </div>
      </aside>
      <main className={styles.workspace}>
        <nav className={styles.tabs} aria-label="Echo sections">
          {tabs.map((tab) => { const Icon = tab.icon; return <button key={tab.id} className={`${styles.tab} ${view === tab.id ? styles.tabActive : ""}`} onClick={() => setView(tab.id)} aria-current={view === tab.id ? "page" : undefined}><Icon />{tab.label}</button>; })}
          <Button appearance="subtle" icon={<MoreHorizontal24Regular />} aria-label="More options" className="more-button" />
        </nav>
        <div className={`${styles.content} content-shell`}>
          {error && <MessageBar intent="error" className="message"><MessageBarBody>{error}</MessageBarBody></MessageBar>}
          {loading ? <div className="loading"><Spinner label="Starting Echo" /></div> : renderView(view, styles, status, events, connected, deviceId, setView, clipboardSync, setClipboardSyncState, pairingQr)}
        </div>
      </main>
      {pairing && <div className="pairing-overlay"><Card className="pairing-card"><div className="pairing-icon">!</div><Title1>Confirm this device</Title1><Text>Compare the code on both screens before trusting the connection.</Text><div className="pairing-code">{pairing.pairing_code}</div><Caption1>{pairing.fingerprint}</Caption1><div className="pairing-actions"><Button appearance="secondary" onClick={() => pair("reject_pairing")}>Reject</Button><Button appearance="primary" onClick={() => pair("confirm_pairing")}>Confirm</Button></div></Card></div>}
    </FluentProvider>
  );
}

function DeviceStatusCard({ styles, connected, state, telemetry, actionMessage, onRestart, onAction }: {
  styles: ReturnType<typeof useStyles>;
  connected: boolean;
  state: string;
  telemetry: DeviceTelemetry | null;
  actionMessage: string | null;
  onRestart: () => void;
  onAction: (action: QuickAction) => void;
}) {
  const BatteryIcon = telemetry?.is_charging ? BatteryCharge20Regular : Battery524Regular;
  const soundSelected = telemetry?.sound_profile !== undefined && telemetry.sound_profile !== "normal";
  return <div className={`${styles.device} device-status-card`}>
    <div className={styles.deviceHeader}>
      <div className="device-phone" aria-hidden="true"><span>EP</span></div>
      <div className="device-status-copy">
        <Text className={styles.deviceName}>Echo Phone</Text>
        <div className="telemetry-row">
          <Bluetooth20Regular title={telemetry?.bluetooth_enabled ? "Bluetooth enabled" : "Bluetooth off or unavailable"} className={telemetry?.bluetooth_enabled ? "telemetry-active" : "telemetry-muted"} />
          <Wifi124Regular title={telemetry?.wifi_connected ? "Wi-Fi connected" : "Wi-Fi disconnected"} className={telemetry?.wifi_connected ? "telemetry-active" : "telemetry-muted"} />
          <span className="battery-status" title={telemetry ? `${telemetry.battery_level}%${telemetry.is_charging ? ", charging" : ""}` : "Battery unavailable"}><BatteryIcon /><small>{telemetry ? `${telemetry.battery_level}%` : "--"}</small></span>
        </div>
        <div className={`connection-pill ${connected ? "connected" : ""}`}><span className="status-dot" /><span>{connected ? "Connected" : state}</span><Button appearance="transparent" size="small" icon={<ArrowSync20Regular />} aria-label="Restart connection" title={connected ? "Connection is active" : "Restart connection"} disabled={connected} onClick={onRestart} /></div>
      </div>
    </div>
    <div className="sim-signals">
      {telemetry?.sim_signals.map((sim) => <span key={sim.subscription_id} className="sim-signal" title={`SIM ${sim.slot_index + 1}: ${sim.carrier_name || "Unknown carrier"}, signal ${sim.signal_level} of 4`}><CellularData124Regular style={{ opacity: Math.max(.25, sim.signal_level / 4) }} /><small>{sim.carrier_name || `SIM ${sim.slot_index + 1}`}</small></span>)}
      {telemetry && telemetry.sim_signals.length === 0 && <span className="sim-signal telemetry-muted"><CellularData124Regular /><small>No SIM signal</small></span>}
    </div>
    <div className="quick-actions">
      <Button appearance="subtle" className={telemetry?.do_not_disturb_enabled ? "quick-action-selected" : undefined} icon={<Prohibited20Regular />} aria-label="Toggle Do Not Disturb" aria-pressed={telemetry?.do_not_disturb_enabled ?? false} title={telemetry?.do_not_disturb_enabled ? "Do Not Disturb is enabled" : "Do Not Disturb is disabled"} disabled={!connected} onClick={() => onAction("toggle_do_not_disturb")} />
      <Button appearance="subtle" className={soundSelected ? "quick-action-selected" : undefined} icon={<Speaker220Regular />} aria-label="Cycle sound profile" aria-pressed={soundSelected} title={`Sound profile: ${telemetry?.sound_profile ?? "unknown"}`} disabled={!connected} onClick={() => onAction("cycle_sound_profile")} />
      <Button appearance="subtle" className={telemetry?.media_playing ? "quick-action-selected" : undefined} icon={<MusicNote220Regular />} aria-label="Play or pause phone media" aria-pressed={telemetry?.media_playing ?? false} title={telemetry?.media_playing ? "Phone media is playing" : "Phone media is paused"} disabled={!connected} onClick={() => onAction("toggle_media_controls")} />
      <Button appearance="subtle" className={telemetry?.find_phone_active ? "quick-action-selected" : undefined} icon={<Phone20Regular />} aria-label="Find my phone" aria-pressed={telemetry?.find_phone_active ?? false} title={telemetry?.find_phone_active ? "Find My Phone is ringing" : "Find My Phone is inactive"} disabled={!connected} onClick={() => onAction("find_my_phone")} />
    </div>
    {actionMessage && <Caption1 className="quick-action-result">{actionMessage}</Caption1>}
  </div>;
}

function renderView(view: View, styles: ReturnType<typeof useStyles>, status: Status | null, events: EchoEvent[], connected: boolean, deviceId: string, setView: (view: View) => void, clipboardSync: boolean, setClipboardSync: (enabled: boolean) => void, pairingQr: PairingQr | null) {
  if (view === "files") return <FilesView styles={styles} connected={connected} events={events} />;
  if (view === "messages") return <MessagesView styles={styles} connected={connected} />;
  if (view === "calls") return <CallsView styles={styles} connected={connected} />;
  if (view === "activity") return <ActivityView styles={styles} events={events} />;
  if (view === "settings") return <SimplePanel styles={styles} title="Settings"><div className="setting-row"><Text>Desktop device ID</Text><Caption1>{status?.device_id ?? "Unavailable"}</Caption1></div><div className="setting-row"><Text>Certificate fingerprint</Text><Caption1 className="fingerprint">{status?.fingerprint ?? "Unavailable"}</Caption1></div><PairingQrCard qr={pairingQr} /><div className="setting-row clipboard-setting"><div><Text weight="semibold">Cross-device copy and paste</Text><Caption1>Synchronize plain text while Echo is connected.</Caption1></div><Switch checked={clipboardSync} onChange={(_, data) => setClipboardSync(data.checked)} /></div><div className="clipboard-help"><Clipboard20Regular /><div><Text weight="semibold">Android background access</Text><Caption1>Android 10+ may restrict background clipboard reads and writes. For a development device, run both commands and restart Echo on the phone:</Caption1><code>adb shell appops set --uid com.echo.android READ_CLIPBOARD allow{"\n"}adb shell appops set --uid com.echo.android WRITE_CLIPBOARD allow</code><Caption1>Availability still depends on the Android build and OEM policy.</Caption1></div></div></SimplePanel>;
  if (view === "help") return <SimplePanel styles={styles} title="Help & Support">Echo connects to your phone over the local Wi-Fi network. Pairing always requires confirmation on both devices.</SimplePanel>;
  return <OverviewView styles={styles} events={events} connected={connected} deviceId={deviceId} onOpenFiles={() => setView("files")} />;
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

function OverviewView({ styles, events, connected, deviceId, onOpenFiles }: { styles: ReturnType<typeof useStyles>; events: EchoEvent[]; connected: boolean; deviceId: string; onOpenFiles: () => void }) {
  return <div className="tab-scroll"><section className={styles.hero}><div className="connection-illustration" aria-hidden="true"><div className="monitor"><div /></div><div className="connection-dots"><i /><i /><i /></div><div className="phone"><span /><b /></div></div><h2 className={styles.heroTitle}>{connected ? "Echo Phone is connected" : "Waiting for Echo Phone"}</h2><Text className={styles.heroText}>{connected ? "Your phone is ready. Open files, check messages, or see recent activity from your device." : "Keep Echo open while the connection is being established."}</Text><Button icon={<FolderOpen24Regular />} className={styles.primaryAction} onClick={onOpenFiles}>Open files</Button></section><div className="overview-device"><div className="device-footer"><span>Device {deviceId}</span><span>Wi-Fi</span></div></div><section className={styles.section}><h3 className={styles.sectionTitle}>Recent activity</h3><ActivityList styles={styles} events={events} /></section><section className={styles.section}><h3 className={styles.sectionTitle}>Now playing</h3><Text className={styles.muted}>No media playing on Echo Phone.</Text></section></div>;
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
  const [currentPath, setCurrentPath] = useState<RemotePath>(REMOTE_STORAGE_ROOT);
  const [pathInput, setPathInput] = useState<string>(REMOTE_STORAGE_ROOT);
  const [pendingPath, setPendingPath] = useState<RemotePath | null>(null);
  const [pendingThumbnail, setPendingThumbnail] = useState<RemotePath | null>(null);
  const [entries, setEntries] = useState<DirectoryEntry[]>([]);
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<string | null>(null);
  const [thumbnail, setThumbnail] = useState<string | null>(null);
  const [transfer, setTransfer] = useState<{ id?: string; name?: string; done: number; total: number; paused: boolean } | null>(null);
  const activeTransferId = useRef<string | null>(null);
  const canceledTransferIds = useRef<Set<string>>(new Set());
  const [pushBusy, setPushBusy] = useState(false);
  const [dropActive, setDropActive] = useState(false);

  async function list(target: RemotePath) {
    if (!connected) {
      setMessage("Connect Echo Phone to browse files.");
      return;
    }
    setBusy(true);
    setMessage(null);
    setThumbnail(null);
    setPendingThumbnail(null);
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
    setTransfer({ name: fileName, done: 0, total: 0, paused: false });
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

  async function chooseUploadFile() {
    if (!connected) {
      setMessage("Connect Echo Phone before sending a file.");
      return;
    }
    try {
      const selected = await open({
        multiple: false,
        directory: false,
        title: "Select a file to upload",
      });
      if (typeof selected === "string") await pushPath(selected);
    } catch (reason) {
      setMessage(String(reason));
    }
  }

  async function downloadRemote(target: RemotePath) {
    setMessage(null);
    try {
      const response = await invoke<string>("pull_file", { remotePath: target });
      setMessage(response.replace(/^OK\t/, ""));
    } catch (reason) {
      setMessage(String(reason));
    }
  }

  function uploadDropped(paths: string[]) {
    void (async () => {
      for (const path of paths) await pushPath(path);
    })();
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
      setThumbnail(bytesToDataUrl(thumbnailEvent.thumbnail_bytes));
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
      setTransfer((current) => ({ id: progress.transfer_id, name: current?.name, done: progress.bytes_done!, total: progress.bytes_total!, paused: current?.paused ?? false }));
    }
    const started = latestTransferEvent?.kind === "transfer-started" ? latestTransferEvent : undefined;
    if (started?.transfer_id) {
      activeTransferId.current = started.transfer_id;
      setTransfer((current) => ({ id: started.transfer_id, name: started.path ?? current?.name, done: 0, total: started.bytes_total ?? current?.total ?? 0, paused: current?.paused ?? false }));
    }
    const complete = latestTransferEvent?.kind === "transfer-complete" ? latestTransferEvent : undefined;
    if (complete && complete.transfer_id && !canceledTransferIds.current.has(complete.transfer_id) && activeTransferId.current === complete.transfer_id) {
      activeTransferId.current = null;
      setTransfer(null);
      setMessage("Transfer complete.");
    }
    const failed = latestTransferEvent?.kind === "transfer-failed" ? latestTransferEvent : undefined;
    if (failed && failed.transfer_id && !canceledTransferIds.current.has(failed.transfer_id) && activeTransferId.current === failed.transfer_id) {
      activeTransferId.current = null;
      setTransfer(null);
      setMessage(failed.message);
    }
  }, [events, pendingPath, pendingThumbnail, currentPath]);

  useEffect(() => {
    if (connected) void list(currentPath);
  }, [connected]);

  const parent = parentRemotePath(currentPath);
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
    <div className="files-header"><div><h2 className={styles.panelTitle}>Files</h2><Text className={styles.muted}>Browse the storage available on Echo Phone.</Text></div><Button icon={<ArrowLeft24Regular />} onClick={() => void list(parent)} disabled={!connected || busy || currentPath === REMOTE_STORAGE_ROOT}>Up</Button></div>
    <div className="remote-path"><input value={pathInput} onChange={(event) => setPathInput(event.target.value)} onKeyDown={(event) => { if (event.key === "Enter") submitPath(); }} aria-label="Remote path" /><Button appearance="primary" onClick={submitPath} disabled={!connected || busy}>{busy ? "Loading" : "List"}</Button><Button className="upload-button" disabled={!connected || pushBusy} onClick={() => void chooseUploadFile()}>{pushBusy ? "Sending" : "Upload"}</Button></div>
    {message && <MessageBar intent={message.startsWith("File uploaded successfully") || message.startsWith("pull started") || message.startsWith("Transfer complete") ? "success" : "error"} className="message"><MessageBarBody>{message}</MessageBarBody><Button className="message-dismiss" appearance="subtle" icon={<Dismiss24Regular />} aria-label="Dismiss message" title="Dismiss message" onClick={() => setMessage(null)} /></MessageBar>}
    {thumbnail && <div className="thumbnail-preview"><Button className="preview-close" appearance="subtle" icon={<Dismiss24Regular />} aria-label="Close preview" title="Close preview" onClick={() => setThumbnail(null)} /><img src={thumbnail} alt="Remote file preview" /></div>}
    <div className={`file-table${dropActive ? " drop-active" : ""}`} role="table" aria-label="Remote files">
      <div className="file-row file-heading" role="row"><span>Name</span><span>Size</span><span>Modified</span><span>Actions</span></div>
      <div className="file-table-body">
        {entries.map((entry) => { const target = childRemotePath(currentPath, entry.name); return <div className="file-row" role="row" key={entry.name}><button className="file-name" onClick={() => navigateToEntry(entry)} onDoubleClick={() => { if (target && !entry.is_dir) void downloadRemote(target); }}>{entry.is_dir ? <Folder24Regular /> : <DocumentFolder24Regular />}{entry.name}</button><span>{entry.is_dir ? "Folder" : formatBytes(entry.size_bytes)}</span><span>{formatDate(entry.modified_unix)}</span><span className="file-actions">{target && !entry.is_dir && <><Button appearance="primary" icon={<ArrowDownload24Regular />} onClick={() => void downloadRemote(target)}>Download</Button><Button appearance="subtle" onClick={() => void requestThumbnail(target)}>Preview</Button></>}</span></div>; })}
      </div>
      {!busy && entries.length === 0 && <div className="file-empty">This folder is empty or has not been loaded yet.</div>}
    </div>
    {transfer && <div className="transfer-status"><div className="transfer-copy"><span>{transfer.name ? `${transfer.name} - ` : ""}{transfer.total ? `Transfer ${transfer.paused ? "paused" : "in progress"}: ${formatBytes(transfer.done)} / ${formatBytes(transfer.total)}` : "Negotiating transfer..."}</span>{transfer.total ? <ProgressBar value={Math.min(transfer.done / transfer.total, 1)} /> : <ProgressBar />}</div><span className="transfer-controls"><Button appearance="subtle" icon={transfer.paused ? <Play24Regular /> : <Pause24Regular />} aria-label={transfer.paused ? "Continue transfer" : "Pause transfer"} title={transfer.paused ? "Continue transfer" : "Pause transfer"} onClick={() => void controlTransfer(transfer.paused ? "resume_transfer" : "pause_transfer")} /><Button appearance="subtle" icon={<Dismiss24Regular />} aria-label="Cancel transfer" title="Cancel transfer" onClick={() => void controlTransfer("cancel_transfer")} /></span></div>}
  </section>;

  async function controlTransfer(command: "pause_transfer" | "resume_transfer" | "cancel_transfer") {
    const transferId = activeTransferId.current;
    if (command === "cancel_transfer") {
      if (transferId) canceledTransferIds.current.add(transferId);
      activeTransferId.current = null;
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

function formatDate(timestamp: number) {
  if (!timestamp) return "-";
  return new Date(timestamp * 1000).toLocaleDateString();
}

function formatTime(timestamp: number) {
  if (!timestamp) return "-";
  return new Date(timestamp * 1000).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
}

function newestNotificationsFirst(notifications: NotificationData[]) {
  return [...notifications].sort((left, right) => right.timestamp_unix - left.timestamp_unix);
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
  return [...merged.values()].sort((left, right) => left.timestamp_unix - right.timestamp_unix);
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
  const [threads, setThreads] = useState<SmsThreadSummary[]>([]);
  const [messages, setMessages] = useState<SmsMessage[]>([]);
  const [selectedThread, setSelectedThread] = useState<SmsThreadSummary | null>(null);
  const [inputText, setInputText] = useState("");
  const [searchText, setSearchText] = useState("");
  const [composingNew, setComposingNew] = useState(false);
  const [recipient, setRecipient] = useState("");
  const [subscriptions, setSubscriptions] = useState<SmsSubscription[]>([]);
  const [selectedSubscriptionId, setSelectedSubscriptionId] = useState<number | null>(null);
  const [error, setError] = useState<string | null>(null);
  const selectedThreadId = useRef<string | null>(null);
  const messageList = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    let cancelled = false;
    let refreshInFlight = false;
    let refreshTimer: number | undefined;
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
      if (!cancelled && connected) {
        refreshTimer = window.setInterval(() => void refreshThreads(), PRODUCTIVITY_REFRESH_INTERVAL_MS);
      }
    };
    void initialize();
    return () => {
      cancelled = true;
      if (refreshTimer !== undefined) window.clearInterval(refreshTimer);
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
    const refreshTimer = connected
      ? window.setInterval(() => void refreshMessages(), PRODUCTIVITY_REFRESH_INTERVAL_MS)
      : undefined;
    return () => {
      cancelled = true;
      if (refreshTimer !== undefined) window.clearInterval(refreshTimer);
    };
  }, [connected, selectedThread?.thread_id]);

  useEffect(() => {
    const frame = requestAnimationFrame(() => {
      const list = messageList.current;
      if (list) list.scrollTop = list.scrollHeight;
    });
    return () => cancelAnimationFrame(frame);
  }, [messages, selectedThread?.thread_id]);

  function openThread(thread: SmsThreadSummary) {
    selectedThreadId.current = thread.thread_id;
    setSelectedThread(thread);
    setMessages([]);
    setInputText("");
    setComposingNew(false);
    setRecipient("");
    setError(null);
  }

  function startNewMessage() {
    selectedThreadId.current = null;
    setSelectedThread(null);
    setMessages([]);
    setInputText("");
    setRecipient("");
    setComposingNew(true);
    setError(null);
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
  const visibleThreads = normalizedSearch
    ? threads.filter((thread) =>
        thread.display_name.toLocaleLowerCase().includes(normalizedSearch)
        || thread.last_body.toLocaleLowerCase().includes(normalizedSearch))
    : threads;
  const selectedSubscription = subscriptions.find((item) => item.subscription_id === selectedSubscriptionId);

  return <section className={styles.panel}>
    <div className="productivity-header"><div><h2 className={styles.panelTitle}>Messages</h2><Text className={styles.muted}>SMS from Echo Phone.</Text></div><Button appearance="outline" icon={<Add24Regular />} onClick={startNewMessage}>New message</Button></div>
    {error && <MessageBar intent="error" className="message"><MessageBarBody>{error}</MessageBarBody></MessageBar>}
    <div className="productivity-layout">
      <div className="message-sidebar">
        <div className="message-search"><Input value={searchText} placeholder="Search messages" contentBefore={<Search24Regular />} onChange={(_, data) => setSearchText(data.value)} /></div>
        <div className="thread-list">
          {visibleThreads.map((thread) => <button className={`thread-row${selectedThread?.thread_id === thread.thread_id ? " selected" : ""}`} key={thread.thread_id} onClick={() => openThread(thread)}><strong>{thread.display_name || thread.thread_id}</strong><span>{thread.last_body}</span><small>{formatDate(thread.timestamp_unix)}</small></button>)}
          {visibleThreads.length === 0 && <div className="file-empty">{threads.length === 0 ? "No SMS conversations." : "No matching conversations."}</div>}
        </div>
      </div>
      <div className="conversation-pane">
        {composingNew && <div className="new-message-recipient"><Text weight="semibold">To</Text><Input autoFocus value={recipient} placeholder="Phone number" onChange={(_, data) => updateRecipient(data.value)} /></div>}
        <div className="message-list" ref={messageList}>
          {messages.map((message) => <div className={`sms-row${message.outgoing ? " outgoing" : ""}`} key={message.id}><span>{message.body}</span><small>{formatDate(message.timestamp_unix)}</small></div>)}
          {selectedThread && messages.length === 0 && <div className="file-empty">No messages in this conversation.</div>}
          {composingNew && messages.length === 0 && <div className="file-empty">Enter a number to start a conversation.</div>}
          {!selectedThread && !composingNew && <div className="file-empty">Select a conversation.</div>}
        </div>
        <div className="message-input-container">
          {subscriptions.length > 1 && <Dropdown inlinePopup appearance="outline" size="small" className="sim-selector" aria-label="SIM for SMS" title={selectedSubscription ? smsSubscriptionLabel(selectedSubscription) : "Select SIM"} value={selectedSubscription ? smsSubscriptionCompactLabel(selectedSubscription) : "Select SIM"} selectedOptions={selectedSubscriptionId === null ? [] : [String(selectedSubscriptionId)]} onOptionSelect={(_, data) => setSelectedSubscriptionId(data.optionValue ? Number(data.optionValue) : null)}>{subscriptions.map((subscription) => <Option key={subscription.subscription_id} value={String(subscription.subscription_id)}>{smsSubscriptionLabel(subscription)}</Option>)}</Dropdown>}
          <Input className="message-input" placeholder={composerPlaceholder} value={inputText} disabled={!connected || (!selectedThread && !composingNew) || !canReply} onChange={(_, data) => setInputText(data.value)} onKeyDown={(event) => { if (event.key === "Enter") void sendMessage(); }} />
          <Button appearance="subtle" icon={<Send20Filled />} aria-label="Send SMS" title="Send SMS" disabled={!connected || (!selectedThread && !composingNew) || !canReply || !inputText.trim()} onClick={() => void sendMessage()} />
        </div>
      </div>
    </div>
  </section>;
}

function CallsView({ styles, connected }: { styles: ReturnType<typeof useStyles>; connected: boolean }) {
  const [calls, setCalls] = useState<CallLogEntry[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [callScrollTop, setCallScrollTop] = useState(0);
  const callRowHeight = 96;
  const overscan = 6;
  const visibleRows = 12;
  const firstVisibleCall = Math.max(0, Math.floor(callScrollTop / callRowHeight) - overscan);
  const lastVisibleCall = Math.min(calls.length, firstVisibleCall + visibleRows + overscan * 2);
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
  return <div className="tab-scroll"><section className={`${styles.panel} calls-panel`}>
    <div className="productivity-header"><div><h2 className={styles.panelTitle}>Calls</h2><Text className={styles.muted}>Call history from Echo Phone.</Text></div></div>
    {error && <MessageBar intent="error" className="message"><MessageBarBody>{error}</MessageBarBody></MessageBar>}
    <div className="calls-layout">
      <div className="call-log-container">
        <div className="call-list calls-list-scroll" onScroll={(event) => setCallScrollTop(event.currentTarget.scrollTop)}>
          <div className="call-list-inner" style={{ height: `${Math.max(calls.length * callRowHeight, 1)}px` }}>{calls.slice(firstVisibleCall, lastVisibleCall).map((call, offset) => { const index = firstVisibleCall + offset; return <div className={`call-row${call.direction === "missed" ? " missed" : ""}`} style={{ top: `${index * callRowHeight}px` }} key={`${call.number}-${call.timestamp_unix}-${index}`}><div><strong>{call.contact_name || call.number || "Unknown number"}</strong>{call.contact_name && <span className="call-number">{call.number}</span>}<span>{call.direction === "missed" ? "Missed call" : call.direction === "outgoing" ? `Outgoing call · ${call.duration_seconds}s` : `Incoming call · ${call.duration_seconds}s`}</span></div><small>{formatDate(call.timestamp_unix)}</small></div>; })}</div>
          {calls.length === 0 && <div className="file-empty">No call history.</div>}
        </div>
      </div>
      <Card className="dialer-skeleton">
        <Call24Filled className="dialer-icon" />
        <Text weight="semibold">Dialing and answering calls coming soon.</Text>
        <Button disabled>Make a call</Button>
      </Card>
    </div>
  </section></div>;
}

function ActivityView({ styles, events }: { styles: ReturnType<typeof useStyles>; events: EchoEvent[] }) { return <div className="tab-scroll"><section><h2 className={styles.panelTitle}>Activity</h2><ActivityList styles={styles} events={events} /></section></div>; }
function ActivityList({ styles, events }: { styles: ReturnType<typeof useStyles>; events: EchoEvent[] }) { return <div className={styles.activity}>{events.slice(0, 8).map((event, index) => { const item = activityItem(event); const Icon = item.icon; return <div className={styles.activityRow} key={`${event.message}-${index}`}><div className={styles.activityIcon}><Icon /></div><div className={styles.activityCopy}><span className={styles.activityTitle}>{item.title}</span><span className={styles.activityDetail}>{item.detail}</span></div><span className={styles.activityTime}>{index === 0 ? "Just now" : `${index} min ago`}</span></div>; })}{events.length === 0 && <Caption1 className={styles.muted}>Nothing new</Caption1>}</div>; }
function RecentNotifications({ styles, notifications, connected, onError, onRemove, onClear }: { styles: ReturnType<typeof useStyles>; notifications: NotificationData[]; connected: boolean; onError: (message: string) => void; onRemove: (id: string) => void; onClear: () => void }) {
  async function clearAll() {
    try { await invoke("clear_notifications"); onClear(); } catch (reason) { onError(String(reason)); }
  }
  return <><div className="notification-section-header"><span className={styles.sectionLabel}>Recent notifications</span>{notifications.length > 0 && <Button appearance="subtle" size="small" disabled={!connected} onClick={clearAll}>Clear all</Button>}</div>{notifications.length === 0 ? <p className={styles.empty}>Nothing new</p> : <div className={styles.notificationList}>{notifications.map((notification) => <NotificationCard key={notification.id} styles={styles} notification={notification} connected={connected} onError={onError} onRemove={onRemove} />)}</div>}</>;
}

function NotificationCard({ styles, notification, connected, onError, onRemove }: { styles: ReturnType<typeof useStyles>; notification: NotificationData; connected: boolean; onError: (message: string) => void; onRemove: (id: string) => void }) {
  const [reply, setReply] = useState("");
  async function run(command: string, args: Record<string, unknown>) {
    try { await invoke(command, args); } catch (reason) { onError(String(reason)); }
  }
  async function sendReply() {
    if (!reply.trim()) return;
    await run("reply_notification", { id: notification.id, text: reply });
    setReply("");
  }
  async function dismiss() {
    try { await invoke("dismiss_notification", { id: notification.id }); onRemove(notification.id); }
    catch (reason) { onError(String(reason)); }
  }
  return <Card className={styles.notificationCard}>
    <div className={styles.notificationHeader}>
      {notification.app_icon_base64 ? <img className={styles.notificationIcon} src={`data:image/png;base64,${notification.app_icon_base64}`} alt="" /> : <div className={`${styles.notificationIcon} notification-icon-placeholder`} aria-hidden="true">{notification.app_name.slice(0, 1).toUpperCase()}</div>}
      <span className={styles.notificationHeaderText}>{notification.app_name}</span>
      <span className={styles.notificationTime}>{formatTime(notification.timestamp_unix)}</span>
      <Button appearance="subtle" size="small" icon={<Dismiss24Regular />} disabled={!connected} aria-label="Dismiss notification" title="Dismiss notification" onClick={dismiss} />
    </div>
    {notification.title && <span className={styles.notificationTitle}>{notification.title}</span>}
    {notification.body && <span className={styles.notificationBody}>{notification.body}</span>}
    {notification.can_reply && <div className={styles.notificationReply}><Input className="notification-reply-input" value={reply} placeholder="Enter a message" disabled={!connected} onChange={(_, data) => setReply(data.value)} onKeyDown={(event) => { if (event.key === "Enter") void sendReply(); }} contentAfter={<Button appearance="transparent" size="small" icon={<Send20Filled />} disabled={!connected || !reply.trim()} aria-label="Send reply" title="Send reply" onClick={sendReply} />} /></div>}
    {notification.actions.length > 0 && <div className={styles.notificationActions}>{notification.actions.map((action) => <Button key={action.action_id} size="small" appearance="outline" disabled={!connected} onClick={() => run("execute_notification_action", { id: notification.id, actionId: action.action_id })}>{action.title}</Button>)}</div>}
  </Card>;
}
function SimplePanel({ styles, title, children }: { styles: ReturnType<typeof useStyles>; title: string; children: ReactNode }) { return <section className={styles.panel}><h2 className={styles.panelTitle}>{title}</h2><Text className={styles.muted}>{children}</Text></section>; }

function activityItem(event: EchoEvent) {
  if (event.kind === "sms-threads") return { icon: Chat24Regular, title: "Messages updated", detail: event.message };
  if (event.kind === "sms-messages") return { icon: Chat24Regular, title: "Conversation loaded", detail: event.message };
  if (event.kind === "sms-received") return { icon: Chat24Regular, title: "New SMS received", detail: "A new message arrived on Echo Phone." };
  if (event.kind === "call-log") return { icon: Call24Regular, title: "Call history updated", detail: event.message };
  if (event.kind === "call-log-entry") return { icon: Call24Regular, title: "New call recorded", detail: "A new call entry arrived from Echo Phone." };
  if (event.kind === "notification-posted") return { icon: DismissCircle24Regular, title: "Notification received", detail: `${event.app_name || "Phone"}: ${event.title || event.body || "New notification"}` };
  if (event.kind === "notification-dismissed") return { icon: Dismiss24Regular, title: "Notification dismissed", detail: "A phone notification was removed." };
  if (event.kind === "notification-sync") return { icon: Chat24Regular, title: "Notifications synchronized", detail: `${event.notifications?.length ?? 0} active notifications available.` };
  if (event.kind === "pairing-required") return { icon: DismissCircle24Regular, title: "New device pairing request", detail: "Confirmation is required on both devices." };
  if (event.kind === "pairing-confirmed") return { icon: Chat24Regular, title: "Device paired", detail: "Echo Phone is now trusted." };
  if (event.kind === "state-changed") return { icon: ChartMultiple24Regular, title: "Connection updated", detail: event.state ?? "Connection state changed." };
  if (event.kind === "error") return { icon: DismissCircle24Regular, title: "Remote operation failed", detail: event.message };
  if (event.kind.includes("directory") || event.kind.includes("file")) return { icon: DocumentFolder24Regular, title: "File activity", detail: "A file operation was received." };
  if (event.kind.includes("download")) return { icon: ArrowDownload24Regular, title: "File downloaded", detail: "Saved from Echo Phone." };
  return { icon: Chat24Regular, title: "Echo activity", detail: event.message.replace(/^.*?\}\s*/, "") || "An event was received." };
}

createRoot(document.getElementById("root")!).render(<StrictMode><App /></StrictMode>);
