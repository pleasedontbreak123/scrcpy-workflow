# PhoneFS v2 Requirement Note

- Status: Approved for v2.0 planning (see `docs/ROADMAP_V2.md`)
- Recorded: 2026-12-28
- Target: future v2 major upgrade
- Implementation status: not started

## Goal

Provide a seamless Windows-to-Android distributed-file-system experience. After one-time setup, the phone's shared storage should appear as a mounted Windows drive and behave like a normal local or network filesystem.

Example:

```text
P:\Download
P:\DCIM\Camera
P:\Pictures\Screenshots
P:\Documents
```

Copying, opening, saving, renaming, creating directories, and deleting should happen directly through Windows Explorer and ordinary Windows applications. A separate manual transfer queue should not be required.

## ADB boundary

- ADB remains part of the official Scrcpy control path in the current architecture.
- The PhoneFS file-data path must not use ADB.
- File discovery, authentication, metadata, reads, and writes must use an independent local-network file protocol.
- The project-wide decision is still open: whether ADB is forbidden only for PhoneFS or should eventually be removed from the entire product.

## Security and privacy requirements

- LAN-only communication; no cloud relay and no public port forwarding.
- Only the bound phone and trusted networks may connect.
- Expose only Android shared storage; never `/data`, app-private data, or system paths.
- Reject path traversal outside the configured shared-storage root.
- Require encrypted transport, device authentication, and a one-time pairing or trusted-account flow.
- Prefer device-key or mutual-TLS authentication over reusable passwords.
- Support a read-only mount mode.
- Stop or reject connections when the phone leaves the trusted network.
- Manager credentials must be stored in Windows Credential Manager or DPAPI, not in Git or plain configuration files.

## User experience requirements

- Mount as a Windows drive letter, default proposal: `P:`.
- Optional custom drive letter.
- Automatic discovery through a stable mDNS service name rather than a changing DHCP address.
- Auto-mount after the trusted, paired phone becomes available.
- Auto-unmount or safe reconnect after network loss.
- Open in Explorer and safety-eject actions in the Tauri manager.
- No transfer queue for normal Explorer copy/move/open/save operations.
- Write operations must refresh Android MediaStore so new photos and videos appear promptly.

## Candidate architectures

### MVP: SMB2/3

- Android phone runs an SMB2/3 file service.
- Windows mounts the share with the native SMB redirector.
- Requires SMB3 encryption and signing, no SMB1, no Guest access, and no anonymous access.
- Avoids ADB and does not require WinFsp on Windows.
- Fastest route for validating mount behavior and usability.
- A vetted existing phone-side service may be used for the prototype; it is not the long-term preferred dependency.

### Preferred self-maintained architecture

- Android Companion App provides the local file service.
- Windows uses Rust with WinFsp to mount the filesystem.
- Transport uses mutual TLS and a framed filesystem RPC protocol, or SFTP with pinned host keys.
- Pairing uses a one-time QR code to exchange device public keys.
- Requires maintaining an Android component and a Windows user-mode filesystem client.

### Non-goals

- SMB/WebDAV/SSH port forwarding to the public Internet.
- Guest or anonymous shares.
- Full-device filesystem access.
- Replacing the official Scrcpy video/control pipeline in v2.0.

## Acceptance criteria for the first PhoneFS prototype

1. A trusted paired phone appears as a drive in Windows Explorer.
2. The user can browse `Download`, `DCIM`, `Pictures`, and `Documents`.
3. Files can be opened and copied without a project-owned transfer queue.
4. A read-only mode prevents all write operations.
5. The manager can mount, unmount, open Explorer, and safely eject.
6. The drive recovers after a brief network interruption.
7. No ADB command is used for file listing, reads, writes, or mounts.
8. The phone leaves the trusted network and the service becomes unavailable.
9. The remote filesystem cannot escape the shared-storage root.
10. Credentials or device keys are not stored in the repository or plain `config.ini`.

## Proposed phases

- v2.0: validate SMB3 mount, discovery, manual mount/unmount, read-only browsing.
- v2.1: write support, pairing, automatic mount, safe eject, media refresh.
- v2.2: reliability, caching, reconnect, large-file performance, change notifications.
- v2.3: self-maintained Companion App with mTLS/SFTP and WinFsp, multi-phone drive letters.

## Open decisions

- Is ADB forbidden only for PhoneFS, or for the entire project?
- Is a required Android Companion App acceptable?
- Initial protocol: SMB3 validation prototype versus immediately building the self-maintained mTLS/WinFsp stack?
- Default mount point: drive letter `P:` versus an Explorer virtual folder.

## Decision baseline

The v2.0 decisions in docs/ROADMAP_V2.md supersede the open questions in this initial note. PhoneFS uses the shared Android Companion identity and direct mTLS transport, mounts through WinFsp as P:, and does not use ADB for file data.
