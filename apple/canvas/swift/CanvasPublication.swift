import CoreGraphics

/// The accepted Canvas 2D display list in canvas coordinates. Path segments
/// already include the transform in force when they were recorded.
enum CanvasCommand {
    case setTransform(CGAffineTransform)
    case fillColor(CGColor)
    case strokeColor(CGColor)
    case lineWidth(CGFloat)
    case beginPath
    case move(CGPoint)
    case line(CGPoint)
    case quad(control: CGPoint, end: CGPoint)
    case cubic(first: CGPoint, second: CGPoint, end: CGPoint)
    case closePath
    case fill(CGPathFillRule)
    case stroke
    case fillRect(CGRect)
    case strokeRect(CGRect)
    case clearRect(CGRect)
}

/// A Canvas node's accepted box and drawing. The scene associates this
/// payload with its node id and generation. A drawing revision is scoped to
/// that node lifetime. Repeating it means the same immutable commands.
///
/// This slice carries recorded commands. A runtime drawer will need a
/// committed handle and arguments upstream of this publication. UIKit
/// consumes the resulting list and has no authority to call the drawer.
///
/// Admission validates all commands before a product can present the list.
/// A command outside this vocabulary is refused by its Canvas 2D name.
struct CanvasPublication {
    let box: CGRect
    let revision: UInt64
#if CANVAS
    let commands: LazyMapSequence<UnsafeBufferPointer<ExactCanvasCommand>, CanvasCommand>
    let scale: CGFloat
    let reset: Bool
#else
    let commands: [CanvasCommand]
#endif
}

/// Project one accepted Canvas node into one layer-backed UIKit view using
/// Core Graphics. Apply only changed Canvas records, after scene acceptance.
/// A changed drawing revision, box or display scale invalidates the backing.
/// An unrelated publication leaves the view's drawing and backing alone.
///
/// One displayed invalidation visits each command once. Filling submits one
/// copy of the current path. Stroking copies it into user space and submits
/// that copy. Count path segments at each paint, including repeated paints
/// of a retained path. Applying the same box and revision visits no commands.
protocol CanvasPresenting {
    @discardableResult func present(_ canvas: CanvasPublication) -> String?
}
