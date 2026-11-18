import Foundation
import CoreGraphics
@main struct Decode {
    static func main() throws {
        var results: [[String: Any]] = []
        for file in CommandLine.arguments.dropFirst() {
            let catalogue = try VectorCatalogue(Data(contentsOf: URL(fileURLWithPath: file)))
            let entries: [[String: Any]] = catalogue.records.sorted { $0.key < $1.key }.map { site, record in
                let paths: [[[Double]]] = record.nodes.compactMap { node in
                    guard let shape = node.shape else { return nil }
                    var segments: [[Double]] = []
                    shape.path.applyWithBlock { pointer in
                        let e = pointer.pointee
                        switch e.type {
                        case .moveToPoint: segments.append([0, e.points[0].x, e.points[0].y])
                        case .addLineToPoint: segments.append([1, e.points[0].x, e.points[0].y])
                        case .addCurveToPoint: segments.append([2, e.points[0].x, e.points[0].y, e.points[1].x, e.points[1].y, e.points[2].x, e.points[2].y])
                        case .closeSubpath: segments.append([3])
                        default: fatalError("unexpected quadratic")
                        }
                    }
                    return segments
                }
                func rowIndex(_ paint: VectorPaint) -> Int {
                    if case let .row(index) = paint { return index }
                    return -1
                }
                let rowChannels: [[Int]] = record.nodes.compactMap { node in
                    guard let shape = node.shape else { return nil }
                    return [rowIndex(shape.fill), rowIndex(shape.stroke)]
                }
                return ["site": site, "paths": paths, "rowChannels": rowChannels,
                        "rows": record.rows.map { ["site": $0.site, "what": UInt32($0.what)] }]
            }
            results.append(["records": catalogue.decodes, "entries": entries])
        }
        FileHandle.standardOutput.write(try JSONSerialization.data(withJSONObject: results))
    }
}
