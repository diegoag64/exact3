import UIKit

@main
final class App: UIResponder, UIApplicationDelegate {
    func application(_ application: UIApplication, configurationForConnecting session: UISceneSession, options: UIScene.ConnectionOptions) -> UISceneConfiguration {
        let configuration = UISceneConfiguration(name: "Trial", sessionRole: session.role)
        configuration.delegateClass = TrialScene.self
        return configuration
    }
}

final class TrialScene: UIResponder, UIWindowSceneDelegate {
    var window: UIWindow?
    func scene(_ scene: UIScene, willConnectTo session: UISceneSession, options: UIScene.ConnectionOptions) {
        guard let scene = scene as? UIWindowScene else {preconditionFailure("window scene required")}
        let window = UIWindow(windowScene: scene)
        window.rootViewController = Applier()
        window.makeKeyAndVisible()
        self.window = window
    }
}

final class Worker {
    let queue = DispatchQueue(label: "scene-comparison.engine")
    private var session: UnsafeMutableRawPointer?
    func boot(width: CGFloat, height: CGFloat, done: @escaping (UnsafeMutableRawPointer) -> Void) {
        queue.async {
            let path = Bundle.main.bundlePath + "/notes/app.contract"
            self.session = path.withCString {sc_create($0, Float(width), Float(height))!}
            let p = sc_initial(self.session!)!
            DispatchQueue.main.async {done(p)}
        }
    }
    func post(_ kind: UInt32, target: UInt32 = 0, text: String = "", marked: Bool = false,
              done: @escaping (UnsafeMutableRawPointer) -> Void) {
        queue.async {
            guard let p = text.withCString({sc_event(self.session!,kind,target,$0,marked ? 1 : 0)}) else {return}
            DispatchQueue.main.async {done(p)}
        }
    }
    deinit { if let p = session {queue.async {sc_free(p)}} }
}
