import Foundation

/// The first of several tries to succeed (connecting to each of harlo's
/// endpoints at once).
enum Race {
    /// Runs `attempt` for each of `items` (the first at once, the others
    /// `headStart` seconds later) and returns the first success; later
    /// successes are closed. harlo itself saying that this phone was removed
    /// ends it at once; another refusal may come from something else at that
    /// address, so the others go on. When everything fails, a refusal is
    /// thrown, else the first item's error.
    static func first(_ items: [URL], headStart: Double,
                      _ attempt: @escaping @Sendable (URL) async throws -> (HarloClient, Ready)) async throws -> (HarloClient, Ready)
    {
        guard !items.isEmpty else { throw HarloError.closed("Harlo has no address to try.") }
        let box = Box(count: items.count)
        return try await withCheckedThrowingContinuation { cont in
            box.set(cont)
            for (i, url) in items.enumerated() {
                Task {
                    if i > 0 { try? await Task.sleep(for: .seconds(headStart)) }
                    if box.isDone { return box.failed(i, HarloError.closed("")) }
                    do {
                        let r = try await attempt(url)
                        if !box.won(r) { await r.0.close() }
                    } catch {
                        box.failed(i, error)
                    }
                }
            }
        }
    }

    final class Box: @unchecked Sendable {
        private let lock = NSLock()
        private var cont: CheckedContinuation<(HarloClient, Ready), Error>?
        private var left: Int
        private var errors: [Int: Error] = [:]
        private var done = false

        init(count: Int) { left = count }

        func set(_ c: CheckedContinuation<(HarloClient, Ready), Error>) {
            lock.lock()
            cont = c
            lock.unlock()
        }

        var isDone: Bool {
            lock.lock()
            defer { lock.unlock() }
            return done
        }

        /// The winner (true), or too late (false: close it).
        func won(_ r: (HarloClient, Ready)) -> Bool {
            lock.lock()
            guard !done, let c = cont else {
                lock.unlock()
                return false
            }
            done = true
            cont = nil
            lock.unlock()
            c.resume(returning: r)
            return true
        }

        func failed(_ i: Int, _ error: Error) {
            lock.lock()
            left -= 1
            errors[i] = error
            var outcome: Error?
            if !done, case HarloError.removed? = error as? HarloError {
                outcome = error
            } else if !done, left == 0 {
                let inOrder = errors.sorted { $0.key < $1.key }.map(\.value)
                outcome = inOrder.first { if case HarloError.denied? = $0 as? HarloError { true } else { false } } ?? inOrder.first
            }
            guard let e = outcome, let c = cont else {
                lock.unlock()
                return
            }
            done = true
            cont = nil
            lock.unlock()
            c.resume(throwing: e)
        }
    }
}
