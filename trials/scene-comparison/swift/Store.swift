import Foundation
import Darwin

protocol ReadStore: AnyObject {
    var state: StateValue { get }
    var count: Int { get }
    var retained: Int { get }
    func node(_ i: Int) -> NodeValue
}

#if SCENE
final class Store: ReadStore {
    let raw: UnsafeMutableRawPointer
    init(_ raw: UnsafeMutableRawPointer) { self.raw = raw }
    deinit { sc_release(raw) }
    var state: StateValue { readState(raw) }
    var count: Int { sc_count(raw) }
    var retained: Int { sc_retained(raw) + malloc_size(Unmanaged.passUnretained(self).toOpaque()) }
    func node(_ i: Int) -> NodeValue { readNode(raw, i) }
}
#else
final class Store: ReadStore {
    // The host owns this model. Capacity is bounded by this screen, not a general scene.
    let rows = UnsafeMutablePointer<NodeValue>.allocate(capacity: 43)
    var count = 0
    var state: StateValue
    var sharedBytes = 0
    init(_ raw: UnsafeMutableRawPointer) {
        state = readState(raw)
        apply(raw)
    }
    deinit { rows.deinitialize(count: count); rows.deallocate() }
    func apply(_ raw: UnsafeMutableRawPointer) {
        defer { sc_release(raw) }
        let next = readState(raw)
        precondition(count == 0 || next.base == state.revision, "projection base refused; restart")
        for i in 0..<sc_removed_count(raw) {
            let id = sc_removed(raw, i)
            if let index = (0..<count).first(where: { rows[$0].id == id }) {
                for j in index..<(count-1) { rows[j] = rows[j+1] }
                rows.advanced(by: count-1).deinitialize(count: 1)
                count -= 1
            }
        }
        for i in 0..<sc_count(raw) {
            let node = readNode(raw, i)
            if let j = (0..<count).first(where: {rows[$0].id == node.id}) { rows[j] = node }
            else {
                precondition(count < 43, "screen capacity exceeded; shrink the trial")
                rows.advanced(by: count).initialize(to: node)
                count += 1
            }
        }
        sharedBytes = sc_shared_bytes(raw)
        state = next
    }
    func node(_ i: Int) -> NodeValue { rows[i] }
    var retained: Int {
        // All measured strings fit Swift's inline representation (15 UTF-8 bytes).
        precondition((0..<count).allSatisfy {rows[$0].name.utf8.count <= 15 && rows[$0].value.utf8.count <= 15})
        return sharedBytes + malloc_size(rows) + malloc_size(Unmanaged.passUnretained(self).toOpaque())
    }
}
#endif

extension ReadStore {
    func kind(_ kind: UInt32) -> NodeValue {
        guard let n = (0..<count).map({node($0)}).first(where: {$0.kind == kind}) else {
            preconditionFailure("missing control; inspect the publication")
        }
        return n
    }
    var listRows: [NodeValue] { (0..<count).map {node($0)}.filter {$0.kind == KINDS_ROW}.sorted {$0.order < $1.order} }
}
