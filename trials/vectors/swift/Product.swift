// The trial product for the size reading: an app with one view, built with
// and without vectors (`-D VECTORS`). With them, it draws the records in
// its bundle's `icons.bin`.
import UIKit

@main
final class ProductDelegate: UIResponder, UIApplicationDelegate {
    var window: UIWindow?
    func application(_ application: UIApplication, didFinishLaunchingWithOptions options: [UIApplication.LaunchOptionsKey: Any]? = nil) -> Bool {
        let window = UIWindow(frame: UIScreen.main.bounds)
        let root = UIViewController()
        root.view.backgroundColor = .systemBackground
        #if VECTORS
        if let url = Bundle.main.url(forResource: "icons", withExtension: "bin"), let data = try? Data(contentsOf: url) {
            var at = 0, k = 0
            while at < data.count, let (record, end) = try? VectorRecord.decode(data, at: at) {
                let view = VectorView(record: record)
                view.frame = CGRect(x: 16 + CGFloat(k % 5) * 64, y: 80 + CGFloat(k / 5) * 64, width: 48, height: 48)
                root.view.addSubview(view)
                at = end
                k += 1
            }
        }
        #endif
        window.rootViewController = root
        window.makeKeyAndVisible()
        self.window = window
        return true
    }
}
