# Scrcpy Workflow v2.0 Roadmap — Companion

- Status: Approved planning baseline
- Decided: 2026-12-28
- Previous stable release: v1.0.0
- Implementation status: not started

## Product statement

v2.0 turns the phone from a Scrcpy endpoint into a trusted local Companion with
two capabilities that remain independent of the official Scrcpy/ADB control
path:

1. **PhoneFS** — mount Android shared storage in Windows Explorer as a normal
   filesystem drive.
2. **Agent Oversight** — monitor generic computer agents on the phone, approve
   exact permission requests, and review changed files and test results.

One Android Companion App and one pairing model provide device identity,
discovery, encryption, and status for both capabilities.

## Decisions locked for v2.0

- Official Scrcpy and its ADB control path remain available and unchanged.
- PhoneFS does not use ADB for listing, metadata, reads, writes, or mounts.
- Agent Oversight does not use ADB.
- v2.0 requires an Android Companion App.
- Phone and PC use direct trusted-LAN communication with mutual TLS and device
  keys; there is no cloud relay and no public Internet exposure.
- Windows mounts PhoneFS through a Rust WinFsp client, default drive `P:`.
- Agent Oversight uses a versioned, agent-neutral protocol.
- At least two agent integrations must prove that Oversight is not Codex-only:
  an MCP tool proxy plus one native hook adapter (Codex is the first reference
  adapter), and a second adapter or generic CLI/MCP integration.
- v2.0 supports one trusted Android phone and one Windows PC. Multi-phone and
  multi-PC operation are deferred.
- The product owns the oversight protocol and phone experience; individual
  agent APIs are isolated in adapters.

## Architecture

```text
Android Companion App
├─ Device identity and QR pairing
├─ Outbound mTLS companion connection
├─ PhoneFS capability
└─ Agent Oversight capability
             │
   trusted LAN / PC hotspot
             │
Windows Companion Gateway (Rust)
├─ TLS 1.3 mutual authentication and capability routing
├─ PhoneFS RPC ↔ WinFsp drive P:
├─ Oversight protocol, policy engine, audit log and notifications
├─ MCP Tool Proxy
└─ Agent adapters and change observers
             │
     Generic computer agents
```

The phone Companion initiates the persistent mTLS connection to the Windows
gateway. This avoids inbound listeners on the phone, keeps the data path local,
and lets the gateway multiplex capability streams over one authenticated peer
relationship.

## Pillar 1: PhoneFS

### User outcome

The phone appears in Windows Explorer as `P:` and behaves like an ordinary file
system. Explorer, Office, image viewers, Git clients, and other applications can
open, copy, save, rename, and delete files directly.

### Required capabilities

- Browse shared storage and common directories: `Download`, `DCIM`, `Pictures`,
  `Documents`, `Movies`.
- Random-access reads and writes with streaming for large files.
- Create files and directories, rename, overwrite policy, and delete.
- Read-only mode.
- MediaStore refresh after phone-side changes to photos and videos.
- Metadata cache, directory batching, sequential readahead, and writeback.
- Reconnect and preserve the drive after a brief network interruption.
- Explicit I/O errors when recovery expires; never report false success.
- Safe eject and Cleanup of temporary files.
- Path confinement to Android shared storage.

### Security

- Default mount `P:`; custom drive letter optional.
- Only the paired phone may serve the filesystem.
- No SMB fallback, ADB tunnel, or public port in the shipping architecture.
- SMB2/3 may be used only as a throwaway technology-validation spike and is not
  a v2.0 delivery dependency.
- Phone filesystem credentials are device keys in Android Keystore and Windows
  DPAPI/certificate storage, not reusable passwords or plain `config.ini`.

## Pillar 2: Agent Oversight

### User outcome

From the phone, the user can follow agent work, answer questions, approve or
reject exact actions, and review changes without being tied to one agent vendor.

### Capabilities

- Task list with host, project, agent, state, and pending attention badge.
- Permission request cards with exact tool, command, paths, environment, and
  short-lived request identifier.
- Decisions: allow once, allow similar action within the current task and
  directory scope, identify/deny, and cancel.
- Changed-file browser with Git or content-hash diffs.
- Test, build, and terminal-result summaries.
- Background notifications when approval or input is required.
- Multiple concurrent sessions with no cross-task approval reuse.

### Generic integration model

- **Oversight Protocol v1** defines structured task, approval, change, result,
  heartbeat, and capability messages.
- **MCP Tool Proxy** provides enforceable approvals for any MCP-capable agent.
- **Native hook adapters** translate existing lifecycle/permission hooks.
  Codex is the first reference adapter, not part of the core protocol.
- **Generic CLI wrapper** supplies observation, Git diff capture, and MCP
  configuration for less integrated agents.
- An agent without hooks/plugins/MCP may be shown in passive-observe mode only;
  the UI must not claim enforceable approval for passive mode.

### Enforcement

- Approval is bound to the exact request payload and cryptographic request nonce.
- A changed command, path, working directory, or task invalidates approval.
- Phone-offline policies that require approval pause the action; they never
  auto-approve on timeout.
- The phone cannot send arbitrary shell commands to the PC.
- Control decisions do not grant access to unrelated files or projects.
- Secret-like files and values are redacted from change previews.

## Shared security baseline

- One-time QR pairing with public-key exchange and device verification.
- TLS 1.3 with mutual authentication on every companion connection.
- Android Keystore for the phone private key; Windows DPAPI/CNG for the host.
- Discovery uses a stable local mDNS identity and never trusts an unauthenticated
  service announcement.
- Trusted Wi-Fi or PC-hosted private hotspot only.
- Reject public networks unless explicitly overridden with a dedicated trusted
  network profile.
- No cloud relay, account service, public listener, or automatic Internet
  exposure.
- Persistent audit log for pairing, mounts, approvals, denials, and policy
  changes.
- Secrets, local configuration, device identifiers, and logs remain excluded
  from Git.

## Delivery milestones

### v2.0.0-alpha.1 — Trust foundation

- Android Kotlin Companion skeleton.
- QR pairing and mutual TLS transport.
- Stable discovery, connection status, reconnect, protocol version negotiation.
- Tauri Companion status page.

### v2.0.0-alpha.2 — PhoneFS read-only

- File protocol specification and conformance tests.
- Rust WinFsp client metadata, directory enumeration, open and read operations.
- Mount `P:` read-only and browse common shared directories.
- No ADB in the PhoneFS path.

### v2.0.0-alpha.3 — PhoneFS read/write

- Create, write, rename, delete, cache, MediaStore refresh, safe eject.
- Reconnect behavior and large-file streaming.
- Read-only policy and path-confinement tests.

### v2.0.0-beta.1 — Oversight protocol and MCP enforcement

- Oversight Protocol v1 and PC policy engine.
- MCP Tool Proxy with allow-once, deny, timeout, and replay protection.
- Phone approval inbox and notification flow.
- Git worktree change capture and redacted diff browser.

### v2.0.0-beta.2 — Generic agent proof

- Codex native hook adapter.
- At least one second integration: Claude Code adapter, another native hook
  adapter, or a complete generic MCP/CLI integration.
- Concurrent sessions, task-scoped policies, audit log, and resume behavior.

### v2.0.0-rc.1 — Hardening and packaging

- Protocol compatibility tests and reconnect/load testing.
- Security review of pairing, approval binding, path confinement, and redaction.
- Windows installer with Manager, supervisor, gateway, and WinFsp prerequisite.
- Signed Android Companion APK for development testing.
- Upgrade and uninstall documentation.

### v2.0.0 — Stable

- Both PhoneFS and Agent Oversight are usable without ADB.
- v1 Scrcpy control remains functional.
- Documentation and release notes complete.

## v2.0.0 acceptance criteria

1. A phone and PC pair once through QR and reconnect without ADB, accounts, or a
   cloud relay.
2. The trusted phone mounts as `P:` and Explorer can browse, open, and copy
   files directly.
3. Read-only mount prevents every mutating filesystem operation.
4. A multi-gigabyte sequential transfer succeeds with integrity checks.
5. A brief network interruption recovers without corrupting files.
6. No PhoneFS operation invokes ADB.
7. Two different agent integrations produce structured approval requests and
   changed-file reviews through the same phone UI.
8. Deny blocks the requested action; allow-once executes only the exact signed
   request; replay and stale approvals fail.
9. Phone offline pauses required approvals and never auto-allows them.
10. Passive observation is clearly distinguished from enforced approval.
11. Secret-like files and values are excluded or redacted from phone previews.
12. Unmounting/uninstalling removes drivers, services, temporary files, and
    remembered trust according to the selected cleanup mode.

## Explicit non-goals for v2.0

- Replacing the official Scrcpy protocol or Android server.
- Removing ADB from the existing v1 Scrcpy display/control path.
- Public-Internet remote access or cloud relay.
- Remote arbitrary shell or full desktop control from the oversight app.
- Multi-user organizations, billing, teams, or centralized policy management.
- Automatic merge, commit, deployment, or destructive action approval.
- iPhone support.
- A synced duplicate of the phone filesystem; PhoneFS is a mounted remote
  filesystem, not a cloud-sync clone.

## Repository evolution

Expected future structure:

```text
android/companion/                 Kotlin Companion App
crates/companion-protocol/         Shared wire types and protocol tests
pc/companion-gateway/              Discovery, mTLS, capabilities, policy, audit
pc/phonefs/                        WinFsp filesystem client
adapters/mcp-proxy/                Generic enforceable tool proxy
adapters/codex/                    First native reference adapter
adapters/<second-agent>/           Second integration proof
manager/                           Tauri Companion UI additions
docs/protocol/                     Versioned specifications
```

## Major risks and controls

- WinFsp requires a one-time driver install: installer detects and explains it;
  uninstall and repair paths are documented.
- Android background restrictions: foreground service, trusted-network policy,
  battery guidance, explicit service status on the phone.
- Remote filesystem latency: metadata batching, cache, readahead and writeback;
  benchmark before alpha.3 exits.
- Agent integration fragmentation: generic protocol, MCP enforcement, adapters,
  and honest passive-mode labels.
- Broad security impact of remote approvals: exact request binding, mTLS,
  replay prevention, no timeout approval, audit logs, and secret redaction.
- Scope overload: only the two pillars and one-phone/one-PC are allowed in
  v2.0; sync, cloud and multi-host features are deferred.