# OneGlass Native Wire Protocol v2

## 1. Network Ports
- **UDP `42899`** (`239.255.42.99` multicast + subnet broadcast): Peer discovery beacons every `2.0s`.
- **TCP `42890`**:
  - `GET /ping` -> `200 OK` JSON `{"ok":true,"ts":...}`
  - `GET /info` -> `200 OK` JSON peer identity & monitors snapshot
  - `GET /file/list?root=<downloads|desktop|documents>&sub=<rel>` (HMAC-SHA256 authenticated)
  - `GET /file/download?root=<...>&rel=<...>` (HMAC-SHA256 authenticated binary stream)
  - `POST /file/upload?name=<...>&size=<...>&tid=<...>` (HMAC-SHA256 authenticated binary stream)
  - `GET /control` -> `HTTP/1.1 101 Switching Protocols\r\n\r\n` followed by UTF-8 newline-delimited JSON (`\n`) bidirectional control frames (`TCP_NODELAY`).
- **UDP `42891`**: Ultra-low-latency media & pointer datagrams (`<= 1380` bytes total per datagram).

## 2. Authentication Headers & Pairing
- First-time pairing over `/control`:
  - `{"type":"pair_request","requestId":"...","pin":"1234","deviceId":"...","deviceName":"...","platform":"darwin|win32"}`
  - `{"type":"pair_result","ok":true,"requestId":"...","sharedSecret":"<64-hex>","hostDeviceId":"...","hostDeviceName":"...","hostPlatform":"..."}`
- Trusted session authentication:
  - `sig = HMAC_SHA256_HEX(sharedSecret, "{deviceId}:{ts}")` (valid within `±600_000 ms`).

## 3. Binary UDP Datagram Header (`16 bytes`, Little-Endian)
| Offset | Size | Field | Description |
|---|---|---|---|
| `0..2` | `2B` | `magic` | ASCII `"OG"` (`0x4F, 0x47`) |
| `2` | `1B` | `pktType` | `0x01` = H.264 Annex-B Video, `0x02` = Stereo PCM16 Audio, `0x03` = Pointer Move |
| `3` | `1B` | `flags` | Video: `bit0 = keyframe`, `bit1 = end_of_frame`; Pointer: `0 = monitor`, `1 = virtual` |
| `4..8` | `u32` | `sessionHash` | FNV-1a 32-bit hash of `sessionId` UTF-8 bytes |
| `8..12` | `u32` | `seq` | Video: `frameSeq`; Audio: `packetSeq`; Pointer: `moveSeq` |
| `12..14` | `u16` | `argA` | Video: `fragIdx`; Audio: `sampleRate / 100` (`480` = 48kHz); Pointer: `nx * 65535` |
| `14..16` | `u16` | `argB` | Video: `fragTotal`; Audio: `stereoFrames`; Pointer: `ny * 65535` |
| `16..` | `0..1360B` | `payload` | Video: H.264 Annex-B slice bytes; Audio: `Int16LE` interleaved L/R; Pointer: empty |
