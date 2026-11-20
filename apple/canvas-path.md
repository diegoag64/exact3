# From a Canvas 2D drawer to the surface

The Apple build selects Canvas 2D from the plan's surface nodes and the data
module's drawer roster. The selected product links the app's data crate
through the drawing carrier. A resident plan with app sources and drawers
selects a single host catalogue that publishes both. In that resident drawing
catalogue, a surface outside the 2D roster is a UIKit container for its
children. The build names each such plan node and surface. When the plan has Image
nodes, the drawing catalogue selects the scene's Image records and the
UIKit image loader. A decoded size refers to the source and generation
in the acknowledged snapshot and enters the existing engine turn before
the next layout. Both kinds advance through the Canvas acknowledgement.
Authored named colour roles in this catalogue use the kernel's Apple
light and dark palette pairs. The GPU presenter for these surfaces is awaited (LLP 1172.018 E3). UIKit supports sRGB drawers.
Build admission names a registered Canvas node whose `color-space` is
computed or names another colour space.

The worker owns the data source and calls it through the shared draw ABI. A
request carries its engine incarnation, canvas lifetime, argument version,
content box, scale and drawing environment. The completion crosses the
engine's typed door. The engine hands UIKit a scene and its drawing rows in
one publication. A changed box clears its previous backing in that
publication. A refused publication keeps the old pixels. The engine
schedules each live canvas with a fresh recorder after a delta refusal.
After a whole refusal it waits for changed input before scheduling a draw.

The drawing leaf sits below the node's ordinary children. It uses a retained
transparent sRGB Core Graphics bitmap in content-box coordinates, with
the display scale mapping points to pixels. The session reads its own view's
display trait when the view joins a window and passes that scale to the drawer.
The backing scale is fixed for the session. A display change while the view is
mounted does not rebuild the backing. The leaf applies an accepted list once
and UIKit displays its image in the view's drawing context. A backing fits the
native side, area and session memory limits before Core Graphics allocates it.
The canvas reports its node and the limit or allocation failure. A failed
replacement keeps the last image.
[Core Graphics bitmap snapshots](https://developer.apple.com/documentation/coregraphics/cgcontext/makeimage()),
[UIKit drawing](https://developer.apple.com/documentation/uikit/uiview/draw(_:)),
[UIKit content scale](https://developer.apple.com/documentation/uikit/uiview/contentscalefactor)

## Awaited scale change check

Mount a session at 2x, draw a rectangle, and change the mounted view's display
trait to 3x without changing its arguments or content box. The new backing
should use 3x with the same logical rectangle. The current session keeps the 2x
backing until a new session is created.

## Replay vocabulary

The shared recorder's `Op` type defines the commands. UIKit replays
`SetTransform`, `FillColor`, `StrokeColor`, `LineWidth`, `BeginPath`,
`MoveTo`, `LineTo`, `QuadTo`, `CubicTo`, `ClosePath`, `Fill`, `Stroke`,
`FillRect`, `StrokeRect` and `ClearRect`. The validator checks finite
operands, invertible transforms, sRGB color components, positive line
widths and the two fill rules.

When the build has the recording, it validates every command before
generating the native product. A compiled Rust drawer's roster declares
surface names and argument counts. Its commands depend on executing its
code with live inputs. At the first draw that emits an unsupported command,
the worker refuses the first such command in recording order. The session
reports the surface and command names, clears the drawing, and retires its
recorder. A partial recording never reaches the view.
