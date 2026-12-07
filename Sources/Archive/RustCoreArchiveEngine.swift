import Foundation

/// Pure-Rust `ArchiveEngine` backed by `mac7zip-core` via UniFFI.
///
/// Handles ZIP, 7z, TAR, GZIP, BZIP2, XZ, and ZSTD in-process with fail-closed
/// validation, staged commit, in-memory password passing (zero `argv` exposure),
/// streaming progress callbacks, and cooperative cancellation.
struct RustCoreArchiveEngine: ArchiveEngine {
    let limits: ExtractionLimits

    init(limits: ExtractionLimits = ExtractionLimits()) {
        self.limits = limits
    }

    func listContents(of archive: URL) async throws -> [ArchiveEntry] {
        try await listContents(of: archive, password: nil)
    }

    func listContents(of archive: URL, password: String?) async throws -> [ArchiveEntry] {
        try await runBlocking {
            let entries = try ffiListArchiveEntries(archivePath: archive.path, password: password)
            return entries.map(Self.mapEntry)
        }
    }

    func test(archive: URL) async throws -> ArchiveTestResult {
        try await test(archive: archive, password: nil)
    }

    func test(archive: URL, password: String?) async throws -> ArchiveTestResult {
        let token = FfiCancelToken()
        return try await withTaskCancellationHandler {
            try await runBlocking {
                let report = try ffiTestArchive(
                    archivePath: archive.path,
                    password: password,
                    cancel: token
                )
                return ArchiveTestResult(passed: report.passed, message: report.message)
            }
        } onCancel: {
            token.cancel()
        }
    }

    func extract(archive: URL, to destination: URL, options: ExtractOptions) async throws {
        try await extract(archive: archive, to: destination, options: options, progress: nil)
    }

    func extract(
        archive: URL,
        to destination: URL,
        options: ExtractOptions,
        progress: (@Sendable (Double, String?) -> Void)?
    ) async throws {
        let targetDir: URL
        if let subfolder = options.createSubfolder, !subfolder.isEmpty {
            targetDir = destination.appendingPathComponent(subfolder, isDirectory: true)
        } else {
            targetDir = destination
        }

        let ffiOptions = FfiExtractOptions(
            password: options.password,
            entries: options.entries,
            overwriteMode: Self.mapOverwriteMode(options.overwriteMode),
            limits: Self.mapLimits(limits),
            eliminateDuplicateRoot: options.eliminateDuplicateRoot,
            stripPaths: options.pathMode == .relative,
            restorePermissions: options.restorePermissions
        )

        let token = FfiCancelToken()
        let callback: FfiProgressCallback? = progress.map(ProgressCallbackAdapter.init(handler:))

        try await withTaskCancellationHandler {
            try await runBlocking {
                _ = try ffiExtractArchive(
                    archivePath: archive.path,
                    destination: targetDir.path,
                    options: ffiOptions,
                    cancel: token,
                    progress: callback
                )
            }
        } onCancel: {
            token.cancel()
        }
    }

    func createArchive(at destination: URL, from sources: [URL], options: ArchiveOptions) async throws {
        try await createArchive(at: destination, from: sources, options: options, progress: nil)
    }

    func createArchive(
        at destination: URL,
        from sources: [URL],
        options: ArchiveOptions,
        progress: (@Sendable (Double, String?) -> Void)?
    ) async throws {
        guard options.format.canCreate else {
            throw ArchiveError.unsupportedFormat(options.format.displayName)
        }
        guard !sources.isEmpty else {
            throw ArchiveError.engineFailure(code: 7, diagnostic: "No sources selected")
        }

        let clampedLevel = UInt8(max(0, min(9, options.compressionLevel)))
        let ffiOptions = FfiCreateOptions(
            format: Self.mapFormat(options.format),
            level: clampedLevel,
            password: options.password,
            encryptFileNames: options.encryptFileNames
        )

        let token = FfiCancelToken()
        let callback: FfiProgressCallback? = progress.map(ProgressCallbackAdapter.init(handler:))
        let sourcePaths = sources.map(\.path)

        try await withTaskCancellationHandler {
            try await runBlocking {
                try ffiCreateArchive(
                    destination: destination.path,
                    sources: sourcePaths,
                    options: ffiOptions,
                    cancel: token,
                    progress: callback
                )
            }
        } onCancel: {
            token.cancel()
        }
    }

    // MARK: - Mapping helpers

    private func runBlocking<T: Sendable>(
        _ body: @escaping @Sendable () throws -> T
    ) async throws -> T {
        try await Task.detached(priority: .userInitiated) {
            do {
                return try body()
            } catch let ffiError as FfiArchiveError {
                throw Self.mapError(ffiError)
            }
        }.value
    }

    static func mapEntry(_ ffi: FfiArchiveEntry) -> ArchiveEntry {
        ArchiveEntry(
            path: ffi.path,
            size: Int64(clamping: ffi.size),
            packedSize: Int64(clamping: ffi.packedSize),
            isDirectory: ffi.isDirectory,
            modificationDate: ffi.modifiedUnixSecs.map { Date(timeIntervalSince1970: TimeInterval($0)) },
            crc: ffi.crc,
            isEncrypted: ffi.isEncrypted,
            method: ffi.method,
            linkTarget: ffi.linkTarget
        )
    }

    static func mapFormat(_ format: ArchiveFormat) -> FfiArchiveFormat {
        switch format {
        case .sevenZip: return .sevenZip
        case .zip: return .zip
        case .tar: return .tar
        case .gzip: return .gzip
        case .bzip2: return .bzip2
        case .xz: return .xz
        case .rar: return .rar
        }
    }

    static func mapOverwriteMode(_ mode: OverwriteMode) -> FfiOverwriteMode {
        switch mode {
        case .ask, .overwrite: return .overwrite
        case .skip: return .skip
        case .rename: return .rename
        }
    }

    static func mapLimits(_ limits: ExtractionLimits) -> FfiExtractionLimits {
        FfiExtractionLimits(
            maxTotalBytes: UInt64(max(0, limits.maxTotalBytes)),
            maxExpansionRatio: limits.maxExpansionRatio,
            maxEntryCount: UInt64(max(0, limits.maxEntryCount))
        )
    }

    static func mapError(_ error: FfiArchiveError) -> ArchiveError {
        switch error {
        case .PasswordRequired:
            return .passwordRequired
        case .WrongPassword:
            return .wrongPassword
        case .Corrupt(let message):
            return .corrupt(message)
        case .UnsupportedFormat(let format):
            return .unsupportedFormat(format)
        case .UnsafeEntry(let paths, let reason):
            return .unsafeEntry(paths: paths, reason: reason)
        case .EntryNotFound(let path):
            return .corrupt("Entry not found: \(path)")
        case .EntryTooLarge(let maxBytes):
            return .unsafeEntry(paths: [], reason: "sizeLimitExceeded (\(maxBytes))")
        case .Cancelled:
            return .cancelled
        case .Io(let message):
            return .engineFailure(code: 2, diagnostic: message)
        }
    }
}

private final class ProgressCallbackAdapter: FfiProgressCallback, @unchecked Sendable {
    private let handler: @Sendable (Double, String?) -> Void

    init(handler: @escaping @Sendable (Double, String?) -> Void) {
        self.handler = handler
    }

    func onProgress(fraction: Double, currentItem: String?) {
        handler(fraction, currentItem)
    }
}

private func ffiListArchiveEntries(archivePath: String, password: String?) throws -> [FfiArchiveEntry] {
    try listArchiveEntries(archivePath: archivePath, password: password)
}

private func ffiTestArchive(archivePath: String, password: String?, cancel: FfiCancelToken) throws -> FfiTestReport {
    try testArchive(archivePath: archivePath, password: password, cancel: cancel)
}

private func ffiExtractArchive(
    archivePath: String,
    destination: String,
    options: FfiExtractOptions,
    cancel: FfiCancelToken,
    progress: FfiProgressCallback?
) throws -> UInt64 {
    try extractArchive(
        archivePath: archivePath,
        destination: destination,
        options: options,
        cancel: cancel,
        progress: progress
    )
}

private func ffiCreateArchive(
    destination: String,
    sources: [String],
    options: FfiCreateOptions,
    cancel: FfiCancelToken,
    progress: FfiProgressCallback?
) throws {
    try createArchive(
        destination: destination,
        sources: sources,
        options: options,
        cancel: cancel,
        progress: progress
    )
}
