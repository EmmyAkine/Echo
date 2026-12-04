# Security Policy

Echo creates a device-local Ed25519 identity and derives self-signed TLS
certificates from it for peer authentication and pairing. The transport,
desktop IPC boundary, and local network lifecycle are described in
[ARCHITECTURE.md](ARCHITECTURE.md).

## Reporting a vulnerability

Do **not** open public GitHub issues for suspected security vulnerabilities.
This includes issues involving the Echo TLS/TCP listener on port `7420`, the
desktop loopback control socket at `127.0.0.1:7430`, pairing or trust decisions,
or exposure of personal device data such as notifications, SMS, call history,
or clipboard contents.

Report vulnerabilities privately to [emmanueloyebamiji03@gmail.com](mailto:emmanueloyebamiji03@gmail.com). Include a
clear description, affected version or commit, reproduction steps, and any
proof-of-concept material needed to assess the impact. Please give maintainers
time to investigate and coordinate a fix before public disclosure.
