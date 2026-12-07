import Foundation

/// Composite `ArchiveEngine` routing mainstream formats (ZIP, 7z, TAR, GZ, BZ2,
/// XZ, ZSTD) to `RustCoreArchiveEngine` and falling back to bundled `7zz` for
/// RAR (read-only), long-tail formats, and advanced `7zz`-only compression flags.
///
/// Security and password errors (`.unsafeEntry`, `.passwordRequired`,
/// `.wrongPassword`, `.cancelled`) never silently fall back to `7zz`.
struct HybridArchiveEngine: ArchiveEngine {
    let primary: ArchiveEngine
    let fallback: ArchiveEngine?

    init(primary: ArchiveEngine, fallback: ArchiveEngine?) {
        self.primary = primary
        self.fallback = fallback
    }

    /// Standard application factory: pairs `RustCoreArchiveEngine` with bundled
    /// `SevenZipEngine` when the `7zz` helper is present.
    static func makeDefault(limits: ExtractionLimits = ExtractionLimits()) -> HybridArchiveEngine {
        let primary = RustCoreArchiveEngine(limits: limits)
        let fallback: ArchiveEngine? = SevenZipLocator.helperURL().map {
            SevenZipEngine(executableURL: $0, limits: limits)
        }
        return HybridArchiveEngine(primary: primary, fallback: fallback)
    }

    /// True when `archive` should be handled natively by `mac7zip-core`.
    static func shouldUseNativeRead(for archive: URL) -> Bool {
        if let detected = ffiDetectFormatFromPath(archive.path) {
            return detected != .rar
        }
        if let byName = ArchiveFormat.detectFromName(archive) {
            return byName != .rar
        }
        let ext = archive.pathExtension.lowercased()
        return ext == "zst" || ext == "zstd" || ext == "tzst"
    }

    /// True when creation options are handled natively by `mac7zip-core`
    /// (in-memory passwords, zero `argv` exposure).
    static func shouldUseNativeCreate(options: ArchiveOptions) -> Bool {
        guard options.format == .zip || options.format == .sevenZip else { return false }
        let adv = options.advanced
        let has7zzOnlyFlags =
            (adv.dictionarySize?.isEmpty == false)
            || (adv.wordSize?.isEmpty == false)
            || (adv.solidBlockSize?.isEmpty == false)
            || (adv.threadCount != nil)
            || (adv.volumeSize?.isEmpty == false)
            || adv.updateMode != .addAndReplace
            || adv.pathMode != .relative
            || adv.deleteSourceAfter
        return !has7zzOnlyFlags
    }

    // MARK: - ArchiveEngine

    func listContents(of archive: URL) async throws -> [ArchiveEntry] {
        guard Self.shouldUseNativeRead(for: archive) else {
            return try await requireFallback().listContents(of: archive)
        }
        do {
            return try await primary.listContents(of: archive)
        } catch ArchiveError.unsupportedFormat {
            if let fallback {
                return try await fallback.listContents(of: archive)
            }
            throw ArchiveError.unsupportedFormat(archive.pathExtension)
        }
    }

    func test(archive: URL) async throws -> ArchiveTestResult {
        guard Self.shouldUseNativeRead(for: archive) else {
            return try await requireFallback().test(archive: archive)
        }
        do {
            return try await primary.test(archive: archive)
        } catch ArchiveError.unsupportedFormat {
            if let fallback {
                return try await fallback.test(archive: archive)
            }
            throw ArchiveError.unsupportedFormat(archive.pathExtension)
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
        guard Self.shouldUseNativeRead(for: archive) else {
            try await requireFallback().extract(archive: archive, to: destination, options: options, progress: progress)
            return
        }
        do {
            try await primary.extract(archive: archive, to: destination, options: options, progress: progress)
        } catch ArchiveError.unsupportedFormat {
            if let fallback {
                try await fallback.extract(archive: archive, to: destination, options: options, progress: progress)
                return
            }
            throw ArchiveError.unsupportedFormat(archive.pathExtension)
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
        if Self.shouldUseNativeCreate(options: options) {
            try await primary.createArchive(at: destination, from: sources, options: options, progress: progress)
            return
        }
        try await requireFallback().createArchive(at: destination, from: sources, options: options, progress: progress)
    }

    private func requireFallback() throws -> ArchiveEngine {
        guard let fallback else { throw ArchiveError.engineNotFound }
        return fallback
    }
}

private func ffiDetectFormatFromPath(_ path: String) -> FfiArchiveFormat? {
    detectFormatFromPath(path: path)
}
