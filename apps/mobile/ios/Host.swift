import UIKit

@main
final class AppDelegate: UIResponder, UIApplicationDelegate {
    func application(_ application: UIApplication,
                     configurationForConnecting scene: UISceneSession,
                     options: UIScene.ConnectionOptions) -> UISceneConfiguration {
        let configuration = UISceneConfiguration(name: nil, sessionRole: scene.role)
        configuration.delegateClass = TerminalScene.self
        return configuration
    }
}

/// The standalone device build has no implicit endpoint or local PTY.
/// Integrators supply a TerminalTransport and attach a validated authority.
@MainActor
private final class UnboundTransport: TerminalTransport {
    func enqueue(_ write: TerminalWrite, for binding: TerminalBinding) throws {
        throw TerminalError.disconnected
    }
    func disconnect(_ binding: TerminalBinding) {}
    func revalidate(_ binding: TerminalBinding) {}
}

final class TerminalScene: UIResponder, UIWindowSceneDelegate {
    var window: UIWindow?
    private var controller: TerminalController?
    #if KHOR_SIM_TEST && targetEnvironment(simulator)
    private let transport = TestTransport()
    private var started = false
    #else
    private let transport = UnboundTransport()
    #endif

    func scene(_ scene: UIScene, willConnectTo session: UISceneSession, options: UIScene.ConnectionOptions) {
        guard let scene = scene as? UIWindowScene,
              let terminal = try? TerminalSession(transport: transport) else { return }
        let screen = TerminalController(session: terminal)
        terminal.setActive(false)
        controller = screen
        window = UIWindow(windowScene: scene)
        window?.rootViewController = screen
        window?.makeKeyAndVisible()
    }

    func sceneWillResignActive(_ scene: UIScene) { controller?.session.setActive(false) }

    func sceneDidBecomeActive(_ scene: UIScene) {
        controller?.session.setActive(true)
        #if KHOR_SIM_TEST && targetEnvironment(simulator)
        guard !started, let controller else { return }
        started = true
        Task { await runTests(controller: controller, transport: transport) }
        #endif
    }

    func sceneDidDisconnect(_ scene: UIScene) {
        controller?.session.detach()
        controller = nil
        window = nil
    }
}
