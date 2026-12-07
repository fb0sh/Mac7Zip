import Foundation

/// Pure-Rust in-process archive reader backed by `mac7zip-core` via UniFFI.
///
/// Safe to invoke inside sandboxed Quick Look extensions (no subprocess, no C
/// archive parser). Decodes legacy non-UTF-8 filenames via `UTF-8 -> GB18030 ->
/// Big5 -> lossy UTF-8`.
enum RustArchiveReader {
    struct Entry: Equatable, Sendable {
        let path: String
        let size: Int64
        let packedSize: Int64
        let isDirectory: Bool
        let modified: Date?
        let crc: String?
        let isEncrypted: Bool
        let method: String?
        let linkTarget: String?

        fileprivate init(ffi: FfiArchiveEntry) {
            self.path = ffi.path
            self.size = Int64(clamping: ffi.size)
            self.packedSize = Int64(clamping: ffi.packedSize)
            self.isDirectory = ffi.isDirectory
            self.modified = ffi.modifiedUnixSecs.map { Date(timeIntervalSince1970: TimeInterval($0)) }
            self.crc = ffi.crc
            self.isEncrypted = ffi.isEncrypted
            self.method = ffi.method
            self.linkTarget = ffi.linkTarget
        }
    }

    /// Lists entries in-process. Returns `nil` when the archive cannot be read
    /// natively (for example RAR or corrupt files).
    static func listEntries(at url: URL, password: String? = nil) -> [Entry]? {
        guard let raw = try? listArchiveEntries(archivePath: url.path, password: password) else {
            return nil
        }
        return raw.map(Entry.init(ffi:))
    }

    /// Extracts a single entry directly into memory, failing closed if the entry
    /// exceeds `maxBytes`.
    static func extractEntry(
        at url: URL,
        path target: String,
        maxBytes: Int = 20 * 1024 * 1024,
        password: String? = nil
    ) -> Data? {
        guard maxBytes >= 0 else { return nil }
        return try? extractArchiveEntryBytes(
            archivePath: url.path,
            entryPath: target,
            maxBytes: UInt64(maxBytes),
            password: password
        )
    }

    /// Decodes raw filename bytes using the UTF-8 -> GB18030 -> Big5 fallback chain.
    static func decodeName(_ bytes: Data, isUTF8: Bool = false) -> String {
        decodeFilenameBytes(bytes: bytes, isUtf8: isUTF8)
    }

    /// Parses raw ZIP central-directory bytes (in-memory) with legacy CJK decoding.
    static func listZipCentralDirectory(in data: Data) -> [Entry]? {
        guard let raw = ffiListZipCentralDirectory(data) else { return nil }
        return raw.map(Entry.init(ffi:))
    }

    /// Parses ZIP central-directory entries from a file URL.
    static func listZipCentralDirectory(inFileAt url: URL) -> [Entry]? {
        guard let data = try? Data(contentsOf: url), data.count > 22 else { return nil }
        return listZipCentralDirectory(in: data)
    }
}

private func ffiListZipCentralDirectory(_ data: Data) -> [FfiArchiveEntry]? {
    listZipCentralDirectory(data: data)
}
