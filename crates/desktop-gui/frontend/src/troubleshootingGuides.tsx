import type { ReactNode } from "react";
import { ArrowLeftRight, Bell, Code2, MessageSquare, Phone as LucidePhone, Router } from "lucide-react";

export type TroubleshootingGuideId = "general" | "calls" | "messages" | "notifications" | "files" | "cli";

export type TroubleshootingGuide = {
  id: TroubleshootingGuideId;
  title: string;
  tag: string;
  detail: string;
  intro: string;
  Icon: typeof Router;
  sections: Array<{ title: string; body: ReactNode }>;
};

export const troubleshootingGuides: TroubleshootingGuide[] = [
  {
    id: "general",
    title: "General Troubleshooting",
    tag: "Network & Discovery",
    detail: "Wi-Fi discovery, pairing, reconnects, router isolation, and Windows firewall checks.",
    intro: "Most Echo features use a direct connection between the desktop and Android app. Work through these checks in order, then try the feature again before changing pairing data.",
    Icon: Router,
    sections: [
      {
        title: "Start with the connection",
        body: <ul>
          <li>Confirm the computer and phone are on the same reachable local network. A guest network may block device-to-device traffic even when both devices have internet access.</li>
          <li>Temporarily disable VPNs, virtual network adapters, hotspot isolation, or router client/AP isolation. Re-enable them one at a time after the connection works.</li>
          <li>Keep Echo open on both devices and make sure Android Battery Saver is not stopping the background service.</li>
          <li>Check the device status in Echo. If it shows disconnected, reconnect before testing calls, messages, notifications, files, or CLI commands.</li>
        </ul>,
      },
      {
        title: "Pairing or discovery is not working",
        body: <ol>
          <li>On Android, choose <strong>Add New PC</strong> and start a fresh scan. Keep the desktop settings page open while the request is pending.</li>
          <li>Compare the six-digit security code shown on both devices before accepting the request.</li>
          <li>Allow the requested local-network and notification permissions. If the phone is already paired under an old identity, remove that old entry from the device list and pair again.</li>
          <li>Do not delete Echo identity files as a first step. They contain trust information and should only be changed after the normal removal and pairing flow has been tried.</li>
        </ol>,
      },
      {
        title: "Windows and security software checks",
        body: <p>Ensure the Windows network profile allows local-device traffic and that the firewall or endpoint security product is not blocking Echo. If it asks for a network permission, allow Echo on private networks. Record which network profile and security product are active before changing rules so the setting can be restored safely.</p>,
      },
      {
        title: "What to include in a report",
        body: <p>Send the device names, whether both devices were on Wi-Fi or a hotspot, the visible connection state, the time of the failure, and the exact feature that failed. Avoid including private message contents, files, pairing codes, or authentication material.</p>,
      },
    ],
  },
  {
    id: "calls",
    title: "Troubleshooting for Calls",
    tag: "Call Logs",
    detail: "Call-history visibility, Android permissions, SIM routing, and connection state.",
    intro: "Echo can display call information supplied by Android. The phone remains the source of truth for call history, permissions, subscriptions, and carrier behavior.",
    Icon: LucidePhone,
    sections: [
      {
        title: "If calls are missing",
        body: <ul>
          <li>Confirm the phone is connected and the Calls feature is enabled in Echo settings.</li>
          <li>On Android, allow the required call-log permission and check that the permission has not been revoked automatically.</li>
          <li>Open the phone&apos;s own call history. If the entry is not present there, Echo cannot display it.</li>
          <li>Reconnect after changing permissions so the desktop receives a fresh snapshot.</li>
        </ul>,
      },
      {
        title: "Dual-SIM and subscription checks",
        body: <p>On dual-SIM phones, verify which subscription handled the call and whether the Android provider exposes that information to the app. Carrier-specific call-log policies can affect labels, numbers, and timestamps even when the connection itself is healthy.</p>,
      },
      {
        title: "What Echo does not provide",
        body: <p>This release is for call-history visibility. It does not route voice audio through the desktop or replace the phone&apos;s dialer. If the phone can place calls normally but a history entry is delayed, test the Android call log first and then reconnect Echo.</p>,
      },
    ],
  },
  {
    id: "messages",
    title: "Troubleshooting for Messages",
    tag: "SMS Sync",
    detail: "SMS permissions, sync delays, Android background limits, and dual-SIM behavior.",
    intro: "Message synchronization depends on Android permissions and the phone&apos;s SMS provider. Start on the phone, then reconnect Echo to request the latest available data.",
    Icon: MessageSquare,
    sections: [
      {
        title: "If messages are not appearing",
        body: <ol>
          <li>Confirm the Messages feature is enabled in Echo and the phone is connected.</li>
          <li>On Android, allow the required SMS permission and confirm that the default Messages app still contains the conversation.</li>
          <li>Open the conversation on the phone, wait briefly, and reconnect Echo. This helps distinguish a provider delay from a transport problem.</li>
          <li>Check Android Battery Saver, Doze, and manufacturer background restrictions. They can pause the service while the phone is idle.</li>
        </ol>,
      },
      {
        title: "Sending or replying fails",
        body: <p>Verify the phone has service and can send the same message from its own Messages app. Carrier restrictions, premium numbers, MMS limits, attachments, and dual-SIM routing are controlled by Android and the carrier. Echo cannot override those rules.</p>,
      },
      {
        title: "Privacy and diagnostics",
        body: <p>When reporting a sync problem, provide the conversation timestamp, whether the message was SMS or MMS, the connection state, and whether the phone&apos;s own Messages app showed it. Do not paste message bodies or phone numbers into a diagnostic report unless they are necessary and have been redacted.</p>,
      },
    ],
  },
  {
    id: "notifications",
    title: "Troubleshooting for Notifications",
    tag: "Push Delivery",
    detail: "Notification access, Windows focus settings, Android background controls, and actions.",
    intro: "Notification delivery has three separate stages: Android must expose the notification, Echo must receive the connected event, and Windows must allow the desktop notification to be shown.",
    Icon: Bell,
    sections: [
      {
        title: "Check both notification paths",
        body: <ul>
          <li>Enable Notifications Sync in Echo settings and confirm the phone remains connected.</li>
          <li>On Android, grant Echo notification access and confirm the source app is allowed to post notifications.</li>
          <li>On Windows, check desktop notification permissions, Focus or Do Not Disturb settings, and per-app notification rules.</li>
          <li>Test with a new notification after changing a setting. Older notifications are not necessarily replayed.</li>
        </ul>,
      },
      {
        title: "Android background restrictions",
        body: <p>Battery Saver, Doze, and manufacturer-specific auto-start or background restrictions can stop delivery while the phone is idle. Remove Echo from restricted-app lists when available, then reopen the app and reconnect. If delivery works only while the app is visible, the phone&apos;s background policy is the first place to investigate.</p>,
      },
      {
        title: "Notification actions",
        body: <p>Reply, dismiss, and other actions depend on what the original Android notification exposes. A notification can be visible while offering no action that Echo is allowed to perform. Test the same notification on the phone before treating a missing action as a desktop connection failure.</p>,
      },
    ],
  },
  {
    id: "files",
    title: "Troubleshooting for File Transfers",
    tag: "P2P Transfer",
    detail: "Destination folders, write permissions, local-network reliability, and transfer speed.",
    intro: "File transfers use the active local connection and write to the configured received-files folder. A successful connection does not guarantee that Windows can write to every destination folder.",
    Icon: ArrowLeftRight,
    sections: [
      {
        title: "The transfer completes but the file is missing",
        body: <ul>
          <li>Open the received-files location shown in Echo settings and confirm the folder still exists.</li>
          <li>Choose a local folder that the current Windows account can write to. Avoid protected system directories and disconnected network drives while testing.</li>
          <li>Changing the destination affects new transfers; it does not move files that were already received.</li>
          <li>Check whether Windows Security or another scanner quarantined, renamed, or delayed the file.</li>
        </ul>,
      },
      {
        title: "The transfer stalls or is slow",
        body: <ol>
          <li>Keep both devices awake and connected to the same reachable network. Avoid guest Wi-Fi, VPN routing, and client isolation.</li>
          <li>Retry with a small file. If the small file works, record the larger file size, observed speed, and where the stall occurs.</li>
          <li>Check whether a firewall, security scanner, or power-saving policy is inspecting the transfer.</li>
          <li>Reconnect before retrying repeatedly so old transfer state does not obscure the new attempt.</li>
        </ol>,
      },
      {
        title: "Android storage checks",
        body: <p>On Android, confirm Echo has access to the selected source or destination and that the storage provider is available. Files in cloud-only providers, removable media, or protected app-specific locations may not behave like ordinary local files.</p>,
      },
    ],
  },
  {
    id: "cli",
    title: "Troubleshooting for the CLI",
    tag: "Command Line",
    detail: "CLI installation, local control, terminal path setup, and command failures.",
    intro: "The Echo CLI is a local control client. The desktop app owns the active connection to Android, while the CLI sends authenticated commands through the desktop control endpoint.",
    Icon: Code2,
    sections: [
      {
        title: "The command is not found",
        body: <ol>
          <li>Open Echo Settings and use <strong>Install / repair CLI</strong> to restore the command-line entry.</li>
          <li>Close and reopen the terminal after installation so it reloads the updated PATH.</li>
          <li>Run <code>echo-cli --status</code>. If the command is still not found, check the CLI status shown in Settings and verify that the install location is present in the current user PATH.</li>
        </ol>,
      },
      {
        title: "The CLI is installed but commands fail",
        body: <ul>
          <li>Make sure Echo desktop is running and the <strong>Allow local CLI control</strong> setting is enabled.</li>
          <li>Confirm a phone is connected in Echo before running a phone-dependent command.</li>
          <li>For <code>echo-cli --notify</code>, confirm the Android app can post notifications and that the phone has not restricted Echo in the background.</li>
          <li>Run the status command first, then retry one command at a time.</li>
        </ul>,
      },
      {
        title: "Useful commands",
        body: <pre><code>{"echo-cli --status\necho-cli --list \"/storage/emulated/0\"\necho-cli --push \"C:\\\\path\\\\to\\\\file.jpg\"\necho-cli --pull \"/storage/emulated/0/file.jpg\""}</code></pre>,
      },
      {
        title: "Sending a notification",
        body: <p><code>echo-cli --notify &quot;Title&quot; &quot;Message body&quot;</code> sends a notification to the connected Android phone through Echo&apos;s authenticated local control path. It does not create a second phone connection. If the command succeeds but nothing appears, check Android notification permission, the phone&apos;s notification channel settings, and whether Echo is allowed to run in the background.</p>,
      },
      {
        title: "If a command still fails",
        body: <p>Record the exact command with private paths and filenames redacted, the output text, the status result, whether the desktop app showed a connected phone, and the time of the attempt. Do not share authentication tokens, pairing codes, message contents, or private file contents. Use the feedback form for a diagnostic report and include whether the failure affects every command or only one feature.</p>,
      },
    ],
  },
];

export const troubleshootingGuidesById = Object.fromEntries(
  troubleshootingGuides.map((guide) => [guide.id, guide]),
) as Record<TroubleshootingGuideId, TroubleshootingGuide>;
