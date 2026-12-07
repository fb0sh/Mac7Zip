import XCTest
@testable import Mac7Zip

private final class SpyArchiveEngine: ArchiveEngine, @unchecked Sendable {
    private let lock = NSLock()
    private var _calls: [String] = []
    var calls: [String] { lock.withLock { _calls } }
    var listResult: Result<[ArchiveEntry], Error> = .success([])
    var extractError: Error?
    var createError: Error?
    var testResult: Result<ArchiveTestResult, Error> = .success(ArchiveTestResult(passed: true, message: "OK"))

    private func record(_ name: String) {
        lock.withLock { _calls.append(name) }
    }

    func createArchive(at destination: URL, from sources: [URL], options: ArchiveOptions) async throws {
        record("create")
        if let createError { throw createError }
    }

    func extract(archive: URL, to destination: URL, options: ExtractOptions) async throws {
        record("extract")
        if let extractError { throw extractError }
    }

    func listContents(of archive: URL) async throws -> [ArchiveEntry] {
        record("list")
        return try listResult.get()
    }

    func test(archive: URL) async throws -> ArchiveTestResult {
        record("test")
        return try testResult.get()
    }
}

final class HybridArchiveEngineTests: XCTestCase {
    func testRoutesMainstreamFormatsToPrimaryAndRarToFallback() async throws {
        let primary = SpyArchiveEngine()
        let fallback = SpyArchiveEngine()
        let hybrid = HybridArchiveEngine(primary: primary, fallback: fallback)

        _ = try await hybrid.listContents(of: URL(fileURLWithPath: "/nonexistent/sample.zip"))
        _ = try await hybrid.listContents(of: URL(fileURLWithPath: "/nonexistent/sample.7z"))
        _ = try await hybrid.listContents(of: URL(fileURLWithPath: "/nonexistent/sample.tar.gz"))
        XCTAssertEqual(primary.calls, ["list", "list", "list"])
        XCTAssertTrue(fallback.calls.isEmpty)

        _ = try await hybrid.listContents(of: URL(fileURLWithPath: "/nonexistent/sample.rar"))
        XCTAssertEqual(fallback.calls, ["list"])
    }

    func testDoesNotFallbackOnSecurityOrPasswordErrors() async throws {
        let primary = SpyArchiveEngine()
        let fallback = SpyArchiveEngine()
        let hybrid = HybridArchiveEngine(primary: primary, fallback: fallback)

        primary.extractError = ArchiveError.unsafeEntry(paths: ["../evil"], reason: "traversal")
        do {
            try await hybrid.extract(
                archive: URL(fileURLWithPath: "/nonexistent/a.zip"),
                to: URL(fileURLWithPath: "/tmp/out"),
                options: ExtractOptions(destination: URL(fileURLWithPath: "/tmp/out"))
            )
            XCTFail("Expected unsafeEntry")
        } catch ArchiveError.unsafeEntry {
            XCTAssertTrue(fallback.calls.isEmpty, "Security refusal must never fall back to 7zz")
        }

        primary.extractError = ArchiveError.wrongPassword
        do {
            try await hybrid.extract(
                archive: URL(fileURLWithPath: "/nonexistent/a.7z"),
                to: URL(fileURLWithPath: "/tmp/out"),
                options: ExtractOptions(password: "bad", destination: URL(fileURLWithPath: "/tmp/out"))
            )
            XCTFail("Expected wrongPassword")
        } catch ArchiveError.wrongPassword {
            XCTAssertTrue(fallback.calls.isEmpty, "Password error must never silently downgrade to 7zz argv")
        }
    }

    func testRarCreationIsRefusedWithoutTouchingEngines() async throws {
        let primary = SpyArchiveEngine()
        let fallback = SpyArchiveEngine()
        let hybrid = HybridArchiveEngine(primary: primary, fallback: fallback)

        do {
            try await hybrid.createArchive(
                at: URL(fileURLWithPath: "/tmp/out.rar"),
                from: [URL(fileURLWithPath: "/tmp/a.txt")],
                options: ArchiveOptions(format: .rar)
            )
            XCTFail("RAR creation must fail")
        } catch ArchiveError.unsupportedFormat {
            XCTAssertTrue(primary.calls.isEmpty)
            XCTAssertTrue(fallback.calls.isEmpty)
        }
    }

    func testAdvancedSplitVolumeCreationRoutesToFallback() async throws {
        let primary = SpyArchiveEngine()
        let fallback = SpyArchiveEngine()
        let hybrid = HybridArchiveEngine(primary: primary, fallback: fallback)

        var options = ArchiveOptions(format: .sevenZip)
        options.advanced.volumeSize = "100m"
        try await hybrid.createArchive(
            at: URL(fileURLWithPath: "/tmp/split.7z"),
            from: [URL(fileURLWithPath: "/tmp/a.txt")],
            options: options
        )
        XCTAssertTrue(primary.calls.isEmpty)
        XCTAssertEqual(fallback.calls, ["create"])
    }

    func testRustCoreEngineEncryptedZipAnd7zRoundTripWithoutSevenZipHelper() async throws {
        let dir = FileManager.default.temporaryDirectory
            .appendingPathComponent("Mac7ZipRustEngine-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }

        let src = dir.appendingPathComponent("secret.txt")
        try "in-memory-secret".write(to: src, atomically: true, encoding: .utf8)

        let engine = HybridArchiveEngine(primary: RustCoreArchiveEngine(), fallback: nil)

        for format in [ArchiveFormat.zip, ArchiveFormat.sevenZip] {
            let archive = dir.appendingPathComponent("enc.\(format.switchValue)")
            try await engine.createArchive(
                at: archive,
                from: [src],
                options: ArchiveOptions(format: format, password: "pw123", compressionLevel: 5)
            )

            let out = dir.appendingPathComponent("out-\(format.switchValue)", isDirectory: true)
            try await engine.extract(
                archive: archive,
                to: out,
                options: ExtractOptions(password: "pw123", destination: out)
            )
            let restored = try String(contentsOf: out.appendingPathComponent("secret.txt"), encoding: .utf8)
            XCTAssertEqual(restored, "in-memory-secret")
        }
    }
}
