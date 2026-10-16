import { StrictMode, useEffect, useMemo, useState } from "react";
import { createRoot } from "react-dom/client";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import {
  Button,
  Caption1,
  Card,
  Divider,
  FluentProvider,
  makeStyles,
  MessageBar,
  MessageBarBody,
  NavDrawer,
  NavDrawerBody,
  NavDrawerHeader,
  NavItem,
  Persona,
  Spinner,
  Subtitle1,
  Text,
  Title1,
  Tooltip,
  webDarkTheme,
} from "@fluentui/react-components";
import "./styles.css";

type View = "overview" | "files" | "productivity" | "activity" | "settings" | "help";

type Status = {
  owner: string;
  control: number;
  state: string;
  device_id: string;
  fingerprint: string;
};

type EchoEvent = {
  kind: string;
  message: string;
  state?: string;
  pairing_code?: string;
  fingerprint?: string;
};

const navItems: { id: View; label: string }[] = [
  { id: "overview", label: "Overview" },
  { id: "files", label: "Files" },
  { id: "productivity", label: "Productivity" },
  { id: "activity", label: "Activity" },
];

const useStyles = makeStyles({
  app: { display: "flex", height: "100vh", backgroundColor: "#111315", color: "#f3f4f6" },
  rail: { width: "264px", flexShrink: 0, borderRight: "1px solid #30343a", backgroundColor: "#17191c" },
  header: { padding: "22px 20px 18px" },
  brand: { letterSpacing: "0.02em" },
  workspace: { flex: 1, minWidth: 0, overflow: "auto" },
  content: { maxWidth: "1120px", margin: "0 auto", padding: "34px 42px 56px" },
  topbar: { display: "flex", alignItems: "center", justifyContent: "space-between", marginBottom: "36px" },
  statusRow: { display: "flex", alignItems: "center", gap: "10px" },
  statusDot: { width: "9px", height: "9px", borderRadius: "50%" },
  grid: { display: "grid", gridTemplateColumns: "minmax(0, 1.25fr) minmax(280px, 0.75fr)", gap: "18px" },
  card: { backgroundColor: "#1a1d21", border: "1px solid #30343a", borderRadius: "6px", boxShadow: "none" },
  hero: { minHeight: "280px", display: "flex", flexDirection: "column", justifyContent: "space-between" },
  cardBody: { padding: "24px" },
  muted: { color: "#a8afb9" },
  activity: { display: "flex", flexDirection: "column", gap: "14px" },
  activityLine: { display: "flex", gap: "10px", alignItems: "flex-start" },
  activityDot: { color: "#6ed7b4", lineHeight: "1.2" },
  sideActions: { display: "flex", gap: "8px", marginTop: "22px" },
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
      if (cancelled) cleanup();
      else unlisten = cleanup;
      return invoke<Status>("desktop_status");
    }).then(setStatus)
      .then(() => invoke<EchoEvent | null>("pending_pairing"))
      .then((pending) => { if (pending) setPairing(pending); })
      .catch((reason) => setError(String(reason)))
      .finally(() => setLoading(false));
    return () => { cancelled = true; unlisten?.(); };
  }, []);

  const connected = status?.state === "Connected";
  const statusColor = connected ? "#6ed7b4" : "#e8b86b";
  const currentTitle = useMemo(() => navItems.find((item) => item.id === view)?.label ?? "Overview", [view]);

  async function pair(action: "confirm_pairing" | "reject_pairing") {
    try { await invoke(action); setPairing(null); } catch (reason) { setError(String(reason)); }
  }

  return (
    <FluentProvider theme={webDarkTheme} className={styles.app}>
      <NavDrawer open type="inline" className={styles.rail} selectedValue={view}>
        <NavDrawerHeader className={styles.header}>
          <Title1 className={styles.brand}>Echo</Title1>
          <Caption1 className={styles.muted}>Your devices, quietly connected.</Caption1>
        </NavDrawerHeader>
        <NavDrawerBody>
          <div className="phone-panel">
            <Persona name="Echo Phone" secondaryText={connected ? "Connected" : status?.state ?? "Starting"} presence={{ status: connected ? "available" : "away" }} />
            <Divider />
            <div className="phone-meta"><span>Device</span><strong>{status?.device_id.slice(0, 8) ?? "..."}</strong></div>
            <div className="phone-meta"><span>Transport</span><strong>Wi-Fi</strong></div>
          </div>
          {navItems.map((item) => <NavItem key={item.id} value={item.id} onClick={() => setView(item.id)}>{item.label}</NavItem>)}
          <div className="rail-spacer" />
          <NavItem value="settings" onClick={() => setView("settings")}>Settings</NavItem>
          <NavItem value="help" onClick={() => setView("help")}>Help & Support</NavItem>
        </NavDrawerBody>
      </NavDrawer>
      <main className={styles.workspace}>
        <div className={styles.content}>
          <header className={styles.topbar}>
            <div><Caption1 className={styles.muted}>Workspace</Caption1><Subtitle1>{currentTitle}</Subtitle1></div>
            <div className={styles.statusRow}><span className={styles.statusDot} style={{ backgroundColor: statusColor }} /><Text>{status?.state ?? "Starting"}</Text></div>
          </header>
          {error && <MessageBar intent="error" className="message"><MessageBarBody>{error}</MessageBarBody></MessageBar>}
          {loading ? <div className="loading"><Spinner label="Starting Echo" /></div> : renderView(view, styles, status, events, connected)}
        </div>
      </main>
      {pairing && <div className="pairing-overlay"><Card className="pairing-card"><div className="pairing-icon">!</div><Title1>Confirm this device</Title1><Text>Compare the code on both screens before trusting the connection.</Text><div className="pairing-code">{pairing.pairing_code}</div><Caption1>{pairing.fingerprint}</Caption1><div className="pairing-actions"><Button appearance="secondary" onClick={() => pair("reject_pairing")}>Reject</Button><Button appearance="primary" onClick={() => pair("confirm_pairing")}>Confirm</Button></div></Card></div>}
    </FluentProvider>
  );
}

function renderView(view: View, styles: ReturnType<typeof useStyles>, status: Status | null, events: EchoEvent[], connected: boolean) {
  if (view === "files") return <FilesView styles={styles} connected={connected} />;
  if (view === "activity") return <ActivityView styles={styles} events={events} />;
  if (view === "settings") return <SettingsView styles={styles} status={status} />;
  if (view === "help") return <HelpView styles={styles} />;
  if (view === "productivity") return <ProductivityView styles={styles} />;
  return <OverviewView styles={styles} status={status} events={events} connected={connected} />;
}

function OverviewView({ styles, status, events, connected }: { styles: ReturnType<typeof useStyles>; status: Status | null; events: EchoEvent[]; connected: boolean }) {
  return <><div className={styles.grid}><Card className={`${styles.card} ${styles.hero}`}><div className={styles.cardBody}><div className={styles.statusRow}><span className={styles.statusDot} style={{ backgroundColor: connected ? "#6ed7b4" : "#e8b86b" }} /><Text>{status?.state ?? "Starting"}</Text></div><Title1 className="hero-title">{connected ? "Echo Phone is ready" : "Waiting for your phone"}</Title1><Text className={styles.muted}>{connected ? "Your phone is connected over Wi-Fi." : "Keep Echo open while the connection is being established."}</Text><div className={styles.sideActions}><Button appearance="primary">Open files</Button><Tooltip content="Upload a file" relationship="label"><Button appearance="secondary">Upload</Button></Tooltip></div></div><div className="card-footer"><Caption1>Device {status?.device_id.slice(0, 8) ?? "..."}</Caption1><Caption1>Wi-Fi</Caption1></div></Card><Card className={`${styles.card} ${styles.cardBody}`}><Subtitle1>Recent activity</Subtitle1><div className={styles.activity}>{events.slice(0, 5).map((event, index) => <div className={styles.activityLine} key={`${event.message}-${index}`}><span className={styles.activityDot}>•</span><Caption1>{event.message}</Caption1></div>)}{events.length === 0 && <Caption1 className={styles.muted}>Nothing new</Caption1>}</div></Card></div><section className="section"><Subtitle1>Now playing</Subtitle1><Text className={styles.muted}>No media playing on Echo Phone.</Text></section></>;
}

function FilesView({ styles, connected }: { styles: ReturnType<typeof useStyles>; connected: boolean }) { return <Card className={`${styles.card} ${styles.cardBody}`}><Title1>Files</Title1><Text className={styles.muted}>{connected ? "Browse folders and move files between Echo and your phone." : "Connect Echo Phone to browse files."}</Text></Card>; }
function ProductivityView({ styles }: { styles: ReturnType<typeof useStyles> }) { return <Card className={`${styles.card} ${styles.cardBody}`}><Title1>Productivity</Title1><Text className={styles.muted}>Notifications, messages, calls, clipboard, and media will live here.</Text></Card>; }
function ActivityView({ styles, events }: { styles: ReturnType<typeof useStyles>; events: EchoEvent[] }) { return <Card className={`${styles.card} ${styles.cardBody}`}><Title1>Activity</Title1><div className={styles.activity}>{events.map((event, index) => <div className={styles.activityLine} key={`${event.message}-${index}`}><span className={styles.activityDot}>•</span><Caption1>{event.message}</Caption1></div>)}</div></Card>; }
function SettingsView({ styles, status }: { styles: ReturnType<typeof useStyles>; status: Status | null }) { return <Card className={`${styles.card} ${styles.cardBody}`}><Title1>Settings</Title1><Divider /><div className="setting-row"><Text>Desktop device ID</Text><Caption1>{status?.device_id ?? "Unavailable"}</Caption1></div><div className="setting-row"><Text>Certificate fingerprint</Text><Caption1 className="fingerprint">{status?.fingerprint ?? "Unavailable"}</Caption1></div></Card>; }
function HelpView({ styles }: { styles: ReturnType<typeof useStyles> }) { return <Card className={`${styles.card} ${styles.cardBody}`}><Title1>Help & Support</Title1><Text className={styles.muted}>Echo connects to your phone over the local Wi-Fi network. Pairing always requires confirmation on both devices.</Text></Card>; }

createRoot(document.getElementById("root")!).render(<StrictMode><App /></StrictMode>);
