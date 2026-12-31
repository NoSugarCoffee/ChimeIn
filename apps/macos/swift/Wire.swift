import AppKit
import Darwin

let chimeinHostBundleID = "com.chimein.macos"
let inlineBundleID = "com.chimein.inputmethod.Inline"
let helperInstall = FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent(
  "Library/Input Methods/ChimeIn Inline.app")
let inlineSocket = FileManager.default.temporaryDirectory.appendingPathComponent(
  "chimein-inline-v1.sock"
).path

enum Op: String, Codable { case begin, update, finish, cancel }
struct Payload: Codable {
  let op: Op
  let session: String
  let target: Int32
  let text: String
}

enum Wire {
  static func makeSocket() -> Int32 {
    let fd = socket(AF_UNIX, SOCK_STREAM, 0)
    guard fd >= 0 else { return -1 }
    _ = fcntl(fd, F_SETFD, FD_CLOEXEC)
    var yes: Int32 = 1
    setsockopt(fd, SOL_SOCKET, SO_NOSIGPIPE, &yes, 4)
    var timeout = timeval(tv_sec: 0, tv_usec: 650000)
    for opt in [SO_RCVTIMEO, SO_SNDTIMEO] {
      setsockopt(fd, SOL_SOCKET, opt, &timeout, socklen_t(MemoryLayout<timeval>.size))
    }
    return fd
  }

  static func address(_ body: (UnsafePointer<sockaddr>, socklen_t) -> Int32) -> Int32 {
    var addr = sockaddr_un()
    let bytes = inlineSocket.utf8CString
    guard bytes.count <= MemoryLayout.size(ofValue: addr.sun_path) else { return -1 }
    addr.sun_family = sa_family_t(AF_UNIX)
    addr.sun_len = UInt8(MemoryLayout<sockaddr_un>.size)
    withUnsafeMutableBytes(of: &addr.sun_path) {
      $0.copyBytes(from: bytes.map { UInt8(bitPattern: $0) })
    }
    let length = socklen_t(addr.sun_len)
    return withUnsafePointer(to: &addr) { ptr in
      ptr.withMemoryRebound(to: sockaddr.self, capacity: 1) { body($0, length) }
    }
  }

  /// Verifies peer UID, bundle identifier, and either an exact executable path
  /// or a bundle-path-independent executable suffix (`.app/Contents/MacOS/chimein`).
  static func peer(
    _ fd: Int32, bundle: String, executable: URL? = nil, executableSuffix: String? = nil
  ) -> Bool {
    var uid: uid_t = 0
    var gid: gid_t = 0
    var pid: pid_t = 0
    var len = socklen_t(MemoryLayout<pid_t>.size)
    guard getpeereid(fd, &uid, &gid) == 0, uid == getuid(),
      getsockopt(fd, SOL_LOCAL, LOCAL_PEERPID, &pid, &len) == 0,
      let app = NSRunningApplication(processIdentifier: pid),
      app.bundleIdentifier == bundle,
      let actualPath = app.executableURL?.resolvingSymlinksInPath().path
    else { return false }
    if let executable {
      return actualPath == executable.resolvingSymlinksInPath().path
    }
    if let executableSuffix {
      return actualPath.hasSuffix(executableSuffix)
    }
    return true
  }

  static func writeAll(_ fd: Int32, _ data: Data) -> Bool {
    data.withUnsafeBytes { buf in
      guard let first = buf.baseAddress else { return false }
      var n = 0
      while n < buf.count {
        let sent = Darwin.send(fd, first.advanced(by: n), buf.count - n, 0)
        if sent <= 0 { return false }
        n += sent
      }
      return true
    }
  }

  static func read(_ fd: Int32, _ count: Int) -> Data? {
    guard count > 0, count <= 131072 else { return nil }
    var data = Data(count: count)
    let length = data.withUnsafeMutableBytes { Darwin.recv(fd, $0.baseAddress, count, MSG_WAITALL) }
    return length == count ? data : nil
  }

  static func request(_ fd: Int32, _ request: Payload) -> EditResult {
    guard let encoded = try? JSONEncoder().encode(request), encoded.count <= 131072 else {
      return .interrupted
    }
    var size = UInt32(encoded.count).bigEndian
    let packet = withUnsafeBytes(of: &size) { Data($0) } + encoded
    guard writeAll(fd, packet), let value = read(fd, 1)?.first,
      let result = EditResult(rawValue: value)
    else { return .uncertain }
    return result
  }

  static func receive(_ fd: Int32) -> Payload? {
    guard let bytes = read(fd, 4) else { return nil }
    let n = bytes.reduce(0) { $0 * 256 + Int($1) }
    guard let data = read(fd, n) else { return nil }
    return try? JSONDecoder().decode(Payload.self, from: data)
  }
}
