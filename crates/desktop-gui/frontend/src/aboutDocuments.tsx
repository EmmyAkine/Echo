import type { ReactNode } from "react";

export type AboutDocument = "licence" | "services" | "privacy" | "notices" | "release_notes";
type LegalAboutDocument = Exclude<AboutDocument, "release_notes">;

export const aboutDocumentBodies: Record<LegalAboutDocument, ReactNode> = {
  licence: <>
    <p><strong>Echo is free and open-source software licensed under the MIT License.</strong></p>
    <p>This page is a readable summary of the licence that applies to the Echo source and distributed software. The complete governing text is included in the project&apos;s <code>LICENSE</code> file.</p>
    <h4>Permission</h4>
    <p>Subject to the copyright and permission notice, you may use, copy, modify, merge, publish, distribute, sublicense, and sell copies of Echo. You may also permit people who receive the software to do the same.</p>
    <p>The copyright notice and permission notice must remain in copies or substantial portions of the software.</p>
    <h4>Warranty and liability</h4>
    <p>Echo is provided <strong>“as is”</strong>, without warranty of any kind, express or implied. This includes warranties of merchantability, fitness for a particular purpose, and non-infringement.</p>
    <p>To the fullest extent permitted by law, the authors and copyright holders are not liable for claims, damages, or other liability arising from the software or its use.</p>
    <h4>Source and notices</h4>
    <p>Echo includes third-party open-source components with their own licence terms. Those terms remain applicable to the relevant component. See <strong>Third-Party Notices &amp; Open Source</strong> in this window and the project dependency manifests for the complete inventory.</p>
    <p>This in-app summary does not replace the full licence text distributed with Echo.</p>
  </>,
  services: <>
    <p><strong>Effective for Echo 0.1.1.</strong> Echo provides local, device-to-device companion features for the devices you choose to pair.</p>
    <h4>What Echo provides</h4>
    <ul>
      <li>Discovery and encrypted communication between a trusted Android phone and Windows PC on a reachable local network.</li>
      <li>Optional file transfers, notifications, messages, call history, clipboard synchronization, telemetry, and device actions.</li>
      <li>A desktop application, Android companion, and authenticated local command-line control surface.</li>
    </ul>
    <h4>Your choices and responsibilities</h4>
    <ul>
      <li>You choose which devices to pair and whether to confirm a pairing request.</li>
      <li>You choose which Android permissions and Echo features to enable.</li>
      <li>You are responsible for protecting access to your Windows account, Android device, paired-device records, and local network.</li>
      <li>You are responsible for the files, messages, notifications, clipboard content, and other data you choose to transfer or expose.</li>
      <li>You must comply with applicable law, carrier terms, workplace policies, and the permissions granted by the people whose data you handle.</li>
    </ul>
    <h4>Network and availability</h4>
    <p>Echo is designed for direct local-network use. It is not an internet relay, emergency communication service, hosted account, backup service, or guarantee that a device will remain reachable. Guest-network isolation, VPNs, firewalls, battery policies, Android manufacturer restrictions, and a powered-off device can prevent a connection.</p>
    <h4>Disconnecting and removing access</h4>
    <p>You can stop the connection, disable features, or remove a paired device from Settings. Removing a device prevents future trusted reconnections until you pair it again. Files already saved outside Echo&apos;s application storage are not automatically deleted when a device is removed.</p>
    <h4>Changes and preview status</h4>
    <p>Echo 0.1.1 is a public preview. Features, permissions, supported Android behavior, and packaging may change in later releases. This page describes the current product behavior and is not a promise that every feature will be available on every device.</p>
    <p>Echo is provided under the MIT License. For software warranty terms, see the licence document in this window.</p>
  </>,
  privacy: <>
    <p><strong>Echo is designed to keep ordinary companion traffic on your own devices.</strong> This statement describes what the Echo 0.1.1 applications process when you enable their features.</p>
    <h4>What Echo processes</h4>
    <ul>
      <li><strong>Device and pairing data:</strong> device identifiers, device names, public identity fingerprints, pairing decisions, and trusted-device records.</li>
      <li><strong>Connection data:</strong> discovery, connection state, reconnection events, error details, and operational logs needed to keep the link working.</li>
      <li><strong>Feature data:</strong> files, notification content and actions, SMS threads and messages, call-log entries, clipboard text, device telemetry, and media state when the corresponding feature is enabled and permitted.</li>
      <li><strong>Desktop settings:</strong> feature switches, theme, notification preferences, CLI control preference, paired-device settings, and the chosen received-files directory.</li>
    </ul>
    <h4>Where data goes</h4>
    <p>Feature data is sent directly between the paired phone and desktop over the Echo connection. Echo does not require a hosted Echo account for the companion connection and does not intentionally route normal sync traffic through a third-party cloud service.</p>
    <p>The desktop also has a local loopback control channel for its own GUI and CLI components. It is bound to the local computer rather than exposed as a second phone connection.</p>
    <h4>Where data is stored</h4>
    <ul>
      <li>Android identity, keys, trust state, settings, and staged application data are kept in Android application storage or the locations selected by Android and the app.</li>
      <li>Desktop identity, keys, trust state, settings, caches, and operational data are kept on the Windows computer running Echo.</li>
      <li>Received files are written to the folder selected in Echo Settings or the default Echo downloads location.</li>
    </ul>
    <p>Files saved to a normal Windows or Android folder become ordinary files under that operating system&apos;s access controls. Removing Echo does not guarantee that separately saved files, copied clipboard content, screenshots, backups, or exported messages are removed.</p>
    <h4>Permissions and feature controls</h4>
    <p>Android permissions determine which data Echo can access. Notification access enables notification mirroring and supported actions. SMS permissions enable SMS history, receiving, and sending. Call-log permission enables call history. Storage access enables file browsing and transfers. Background and battery access help the service remain available. Clipboard Sync and the desktop feature switches let you turn optional data flows off.</p>
    <p>If you deny or later revoke a permission, Echo should stop using the related capability, although data already transferred to the other device may remain there until you remove it.</p>
    <h4>Security</h4>
    <p>Echo creates a device-local Ed25519 identity, uses TLS for the Echo connection, and requires an explicit pairing confirmation before trusting a new peer. A changed identity is treated as a possible key change instead of being silently accepted.</p>
    <p>No software can guarantee security on a compromised phone, compromised Windows account, hostile local network, rooted device, or system with malware. Keep both devices updated and protect access to them.</p>
    <h4>Feedback and support</h4>
    <p>If you use Echo&apos;s feedback flow, your default email application and email provider handle the message you choose to send. Include only diagnostic or personal content you are comfortable sharing. Do not send security reports through a public issue or ordinary feedback channel; follow <code>SECURITY.md</code> for private reporting guidance.</p>
  </>,
  notices: <>
    <p><strong>Echo combines original Echo code with open-source software.</strong> Each dependency remains subject to its own licence, copyright, and notice requirements.</p>
    <h4>Desktop application</h4>
    <ul>
      <li><strong>Tauri</strong> provides the native desktop shell and application bridge.</li>
      <li><strong>React</strong> and <strong>React DOM</strong> provide the interface runtime.</li>
      <li><strong>Fluent UI</strong>, <strong>Lucide</strong>, and <strong>QRCode</strong> provide interface components, icons, and QR generation.</li>
      <li><strong>Vite</strong>, TypeScript, and the font packages provide the frontend build and presentation tooling.</li>
    </ul>
    <h4>Rust workspace</h4>
    <ul>
      <li><strong>Tokio</strong> provides asynchronous runtime and networking primitives.</li>
      <li><strong>Serde</strong>, <strong>bincode</strong>, <strong>UUID</strong>, and <strong>bitflags</strong> support protocol data and identifiers.</li>
      <li><strong>rustls</strong>, <strong>tokio-rustls</strong>, <strong>ring</strong>, and <strong>rcgen</strong> support encrypted connections, cryptographic operations, and device certificates.</li>
      <li><strong>JNI</strong> connects the shared Rust transport to the Android application.</li>
      <li><strong>tracing</strong>, <strong>rusqlite</strong>, shell parsing, and supporting crates provide logging, local persistence, and desktop control features.</li>
    </ul>
    <h4>Android application</h4>
    <ul>
      <li><strong>Kotlin</strong>, <strong>AndroidX</strong>, and <strong>Jetpack Compose</strong> provide the Android application and UI.</li>
      <li><strong>Material 3</strong> and AndroidX activity/core components provide UI and lifecycle integration.</li>
      <li><strong>Google Play services code scanner</strong> provides the optional QR scanning flow used for pairing.</li>
    </ul>
    <h4>Complete release notices</h4>
    <p>This in-app page is intentionally a short overview so it does not load the full dependency notice archive into Echo&apos;s runtime. Use <strong>Open full notices</strong> below to open the generated release file installed in Echo&apos;s local licence folder.</p>
    <p>The complete dependency versions and transitive dependency sets are generated from the shipped release manifests and lockfiles:</p>
    <ul>
      <li><code>Cargo.toml</code> and <code>Cargo.lock</code> for the Rust workspace.</li>
      <li><code>package.json</code> and <code>package-lock.json</code> for the desktop frontend.</li>
      <li><code>android-release/app/build.gradle.kts</code> and the Android Gradle configuration for the production companion.</li>
    </ul>
    <p>Those projects retain their own licence notices. Echo does not claim ownership of third-party names, logos, libraries, or trademarks. If a distributed package includes a component-specific notice, that notice applies to the relevant component.</p>
    <h4>Echo source licence</h4>
    <p>Original Echo source is distributed under the MIT License. See <strong>Echo Software Licence Terms</strong> and the full <code>LICENSE</code> file for the governing terms.</p>
  </>,
};
