// A host's reading of a revision through the generated reader: the tree from its roots, then
// its removals. `swift_reader.rs` builds this as a library and hands it a live revision with
// the C functions that read it.
import Foundation

public typealias Header = @convention(c) (UnsafeRawPointer?) -> UnsafePointer<ExactSceneHeader>?
public typealias Rows = @convention(c) (UnsafeRawPointer?, UInt32, UnsafeMutablePointer<Int>?) -> UnsafeRawPointer?

struct Held: SceneRevision {
    let raw: UnsafeRawPointer
    let read: Rows
    func rows(_ array: SceneArray, _ count: inout Int) -> UnsafeRawPointer? { read(raw, array.rawValue, &count) }
}

@_cdecl("exact_read_revision")
public func readRevision(_ raw: UnsafeRawPointer, _ header: Header, _ read: Rows,
                         _ out: UnsafeMutablePointer<UInt8>, _ capacity: Int) -> Int {
    let r = Held(raw: raw, read: read)
    let nodes = Dictionary(uniqueKeysWithValues: r.nodes.map { ($0.node, $0) })
    let texts = Dictionary(uniqueKeysWithValues: r.texts.map {
        ($0.node, sceneString(r.utf8, $0.text_offset, $0.text_count))
    })
    var lines: [String] = []
    func visit(_ id: UInt32, _ depth: Int) {
        let pad = String(repeating: "  ", count: depth)
        guard let n = nodes[id] else { return lines.append(pad + "\(id) has no record") }
        lines.append(pad + "\(id) \(texts[id] ?? "")")
        r.children[Int(n.children_offset)..<Int(n.children_offset + n.children_count)].forEach { visit($0, depth + 1) }
    }
    r.children[0..<Int(header(raw)!.pointee.roots)].forEach { visit($0, 0) }
    r.removals.forEach { lines.append("removes \($0.key) from \(SceneTable(rawValue: $0.table)!)") }
    let bytes = Array(lines.joined(separator: "\n").utf8)
    out.update(from: bytes, count: min(bytes.count, capacity))
    return bytes.count
}
