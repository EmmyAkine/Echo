import { StrictMode, useEffect, useState, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import {
  ArrowDownload24Regular,
  Chat24Regular,
  ChartMultiple24Regular,
  DismissCircle24Regular,
  DocumentFolder24Regular,
  Folder24Regular,
  FolderOpen24Regular,
  Home24Regular,
  MoreHorizontal24Regular,
  Play24Regular,
  QuestionCircle24Regular,
  Settings24Regular,
} from "@fluentui/react-icons";
import {
  Button,
  Caption1,
  Card,
  Divider,
  FluentProvider,
  makeStyles,
  MessageBar,
  MessageBarBody,
  Spinner,
  Text,
  Title1,
  webDarkTheme,
} from "@fluentui/react-components";
import "./styles.css";

type View = "overview" | "files" | "productivity" | "activity" | "settings" | "help";
type Status = { owner: string; control: number; state: string; device_id: string; fingerprint: string };
type EchoEvent = { kind: string; message: string; state?: string; pairing_code?: string; fingerprint?: string };

const tabs: { id: View; label: string; icon: typeof Home24Regular }[] = [
  { id: "overview", label: "Overview", icon: Home24Regular },
  { id: "files", label: "Files", icon: Folder24Regular },
  { id: "productivity", label: "Messages", icon: Chat24Regular },
  { id: "activity", label: "Activity", icon: ChartMultiple24Regular },
];

const useStyles = makeStyles({
  app: { display: "flex", height: "100vh", minWidth: "980px", backgroundColor: "#1c1c1c", color: "#f0f0f0" },
  sidebar: { width: "340px", flexShrink: 0, display: "flex", flexDirection: "column", padding: "28px 28px 20px", backgroundColor: "#202020", borderRight: "1px solid #2e2e2e" },
  brand: { marginBottom: "4px", fontSize: "24px", fontWeight: 600 },
  tagline: { color: "#737373" },
  device: { marginTop: "30px", padding: "20px 18px", backgroundColor: "#252525", border: "1px solid #2e2e2e", borderRadius: "8px" },
  deviceHeader: { display: "flex", alignItems: "center", gap: "12px" },
  deviceAvatar: { width: "44px", height: "44px", display: "grid", placeItems: "center", borderRadius: "50%", color: "#3ecf6e", backgroundColor: "#2a2a2a" },
  deviceName: { fontSize: "16px", fontWeight: 600 },
  deviceState: { display: "flex", alignItems: "center", gap: "6px", marginTop: "3px", color: "#3ecf6e", fontSize: "13px" },
  divider: { margin: "20px 0" },
  deviceMeta: { display: "flex", justifyContent: "space-between", paddingTop: "10px", color: "#737373", fontSize: "13px" },
  deviceValue: { color: "#c0c0c0", fontWeight: 500 },
  sidebarActions: { display: "grid", gridTemplateColumns: "1fr 1fr", gap: "12px", marginTop: "24px" },
  sidebarButton: { justifyContent: "center", height: "38px" },
  notifications: { marginTop: "34px" },
  sectionLabel: { color: "#737373", fontSize: "11px", letterSpacing: "0.04em", textTransform: "uppercase" },
  empty: { marginTop: "18px", color: "#737373", fontSize: "14px" },
  sidebarFooter: { display: "flex", flexDirection: "column", gap: "2px", marginTop: "auto" },
  footerButton: { justifyContent: "flex-start", color: "#c0c0c0" },
  workspace: { flex: 1, minWidth: 0, overflow: "auto", backgroundColor: "#1c1c1c" },
  tabs: { display: "flex", alignItems: "stretch", height: "62px", padding: "0 34px", borderBottom: "1px solid #2e2e2e" },
  tab: { display: "flex", alignItems: "center", gap: "8px", marginRight: "10px", padding: "0 16px", color: "#737373", border: 0, borderBottom: "2px solid transparent", background: "transparent", cursor: "pointer" },
  tabActive: { color: "#3ecf6e", borderBottomColor: "#3ecf6e" },
  content: { maxWidth: "1100px", minHeight: "calc(100vh - 62px)", margin: "0 auto", padding: "8px 40px 56px" },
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
  panel: { padding: "28px", backgroundColor: "#202020", border: "1px solid #2e2e2e", borderRadius: "8px" },
  panelTitle: { marginBottom: "12px", fontSize: "24px", fontWeight: 600 },
});

function App() {
  const styles = useStyles();
  const [view, setView] = useState<View>("overview");
  const [status, setStatus] = useState<Status | null>(null);
  const [events, setEvents] = useState<EchoEvent[]>([]);
  const [pairing, setPairing] = useState<EchoEvent | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let unlisten: (() => void) | undefined;
    let cancelled = false;
    listen<EchoEvent>("echo://event", (event) => {
      setEvents((current) => [event.payload, ...current].slice(0, 80));
      if (event.payload.kind === "pairing-required") setPairing(event.payload);
      if (event.payload.state) setStatus((current) => current ? { ...current, state: event.payload.state! } : current);
    }).then((cleanup) => {
      if (cancelled) cleanup(); else unlisten = cleanup;
      return invoke<Status>("desktop_status");
    }).then(setStatus)
      .then(() => invoke<EchoEvent | null>("pending_pairing"))
      .then((pending) => { if (pending) setPairing(pending); })
      .catch((reason) => setError(String(reason)))
      .finally(() => setLoading(false));
    return () => { cancelled = true; unlisten?.(); };
  }, []);

  async function pair(action: "confirm_pairing" | "reject_pairing") {
    try { await invoke(action); setPairing(null); } catch (reason) { setError(String(reason)); }
  }

  const connected = status?.state === "Connected";
  const deviceId = status?.device_id.slice(0, 8) ?? "...";

  return (
    <FluentProvider theme={webDarkTheme} className={styles.app}>
      <aside className={styles.sidebar}>
        <Title1 className={styles.brand}>Echo</Title1>
        <Caption1 className={styles.tagline}>Your devices, quietly connected.</Caption1>
        <div className={styles.device}>
          <div className={styles.deviceHeader}>
            <div className={styles.deviceAvatar}>EP</div>
            <div><Text className={styles.deviceName}>Echo Phone</Text><span className={styles.deviceState}><span className="status-dot" />{connected ? "Connected" : status?.state ?? "Starting"}</span></div>
          </div>
          <Divider className={styles.divider} />
          <div className={styles.deviceMeta}><span>Device</span><strong className={styles.deviceValue}>{deviceId}</strong></div>
          <div className={styles.deviceMeta}><span>Transport</span><strong className={styles.deviceValue}>Wi-Fi</strong></div>
        </div>
        <div className={styles.sidebarActions}>
          <Button icon={<FolderOpen24Regular />} className={styles.sidebarButton} onClick={() => setView("files")}>Files</Button>
          <Button icon={<Play24Regular />} className={styles.sidebarButton} onClick={() => setView("productivity")}>Media</Button>
        </div>
        <section className={styles.notifications}><span className={styles.sectionLabel}>Recent notifications</span><p className={styles.empty}>Nothing new</p></section>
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
        <div className={styles.content}>
          {error && <MessageBar intent="error" className="message"><MessageBarBody>{error}</MessageBarBody></MessageBar>}
          {loading ? <div className="loading"><Spinner label="Starting Echo" /></div> : renderView(view, styles, status, events, connected, deviceId, setView)}
        </div>
      </main>
      {pairing && <div className="pairing-overlay"><Card className="pairing-card"><div className="pairing-icon">!</div><Title1>Confirm this device</Title1><Text>Compare the code on both screens before trusting the connection.</Text><div className="pairing-code">{pairing.pairing_code}</div><Caption1>{pairing.fingerprint}</Caption1><div className="pairing-actions"><Button appearance="secondary" onClick={() => pair("reject_pairing")}>Reject</Button><Button appearance="primary" onClick={() => pair("confirm_pairing")}>Confirm</Button></div></Card></div>}
    </FluentProvider>
  );
}

function renderView(view: View, styles: ReturnType<typeof useStyles>, status: Status | null, events: EchoEvent[], connected: boolean, deviceId: string, setView: (view: View) => void) {
  if (view === "files") return <SimplePanel styles={styles} title="Files">{connected ? "Browse folders and move files between Echo and your phone." : "Connect Echo Phone to browse files."}</SimplePanel>;
  if (view === "productivity") return <SimplePanel styles={styles} title="Messages">Notifications, messages, calls, clipboard, and media will live here.</SimplePanel>;
  if (view === "activity") return <ActivityView styles={styles} events={events} />;
  if (view === "settings") return <SimplePanel styles={styles} title="Settings"><div className="setting-row"><Text>Desktop device ID</Text><Caption1>{status?.device_id ?? "Unavailable"}</Caption1></div><div className="setting-row"><Text>Certificate fingerprint</Text><Caption1 className="fingerprint">{status?.fingerprint ?? "Unavailable"}</Caption1></div></SimplePanel>;
  if (view === "help") return <SimplePanel styles={styles} title="Help & Support">Echo connects to your phone over the local Wi-Fi network. Pairing always requires confirmation on both devices.</SimplePanel>;
  return <OverviewView styles={styles} events={events} connected={connected} deviceId={deviceId} onOpenFiles={() => setView("files")} />;
}

function OverviewView({ styles, events, connected, deviceId, onOpenFiles }: { styles: ReturnType<typeof useStyles>; events: EchoEvent[]; connected: boolean; deviceId: string; onOpenFiles: () => void }) {
  return <><section className={styles.hero}><div className="connection-illustration" aria-hidden="true"><div className="monitor"><div /></div><div className="connection-dots"><i /><i /><i /></div><div className="phone"><span /><b /></div></div><h2 className={styles.heroTitle}>{connected ? "Echo Phone is connected" : "Waiting for Echo Phone"}</h2><Text className={styles.heroText}>{connected ? "Your phone is ready. Open files, check messages, or see recent activity from your device." : "Keep Echo open while the connection is being established."}</Text><Button icon={<FolderOpen24Regular />} className={styles.primaryAction} onClick={onOpenFiles}>Open files</Button></section><section className={styles.section}><h3 className={styles.sectionTitle}>Recent activity</h3><ActivityList styles={styles} events={events} /><div className="device-footer"><span>Device {deviceId}</span><span>Wi-Fi</span></div></section><section className={styles.section}><h3 className={styles.sectionTitle}>Now playing</h3><Text className={styles.muted}>No media playing on Echo Phone.</Text></section></>;
}

function ActivityView({ styles, events }: { styles: ReturnType<typeof useStyles>; events: EchoEvent[] }) { return <section><h2 className={styles.panelTitle}>Activity</h2><ActivityList styles={styles} events={events} /></section>; }
function ActivityList({ styles, events }: { styles: ReturnType<typeof useStyles>; events: EchoEvent[] }) { return <div className={styles.activity}>{events.slice(0, 8).map((event, index) => { const item = activityItem(event); const Icon = item.icon; return <div className={styles.activityRow} key={`${event.message}-${index}`}><div className={styles.activityIcon}><Icon /></div><div className={styles.activityCopy}><span className={styles.activityTitle}>{item.title}</span><span className={styles.activityDetail}>{item.detail}</span></div><span className={styles.activityTime}>{index === 0 ? "Just now" : `${index} min ago`}</span></div>; })}{events.length === 0 && <Caption1 className={styles.muted}>Nothing new</Caption1>}</div>; }
function SimplePanel({ styles, title, children }: { styles: ReturnType<typeof useStyles>; title: string; children: ReactNode }) { return <section className={styles.panel}><h2 className={styles.panelTitle}>{title}</h2><Text className={styles.muted}>{children}</Text></section>; }

function activityItem(event: EchoEvent) {
  if (event.kind === "pairing-required") return { icon: DismissCircle24Regular, title: "New device pairing request", detail: "Confirmation is required on both devices." };
  if (event.kind === "pairing-confirmed") return { icon: Chat24Regular, title: "Device paired", detail: "Echo Phone is now trusted." };
  if (event.kind === "state-changed") return { icon: ChartMultiple24Regular, title: "Connection updated", detail: event.state ?? "Connection state changed." };
  if (event.kind.includes("directory") || event.kind.includes("file")) return { icon: DocumentFolder24Regular, title: "File activity", detail: "A file operation was received." };
  if (event.kind.includes("download")) return { icon: ArrowDownload24Regular, title: "File downloaded", detail: "Saved from Echo Phone." };
  return { icon: Chat24Regular, title: "Echo activity", detail: event.message.replace(/^.*?\}\s*/, "") || "An event was received." };
}

createRoot(document.getElementById("root")!).render(<StrictMode><App /></StrictMode>);
