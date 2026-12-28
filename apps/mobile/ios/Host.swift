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

final class TerminalScene: UIResponder, UIWindowSceneDelegate {
    var window: UIWindow?
    private var controller: TerminalController?
    private var started = false
    #if KHOR_SIM_TEST && targetEnvironment(simulator)
    private let transport = TestTransport()
    #else
    private let transport = RemoteTransport()
    #endif

    func scene(_ scene: UIScene, willConnectTo session: UISceneSession, options: UIScene.ConnectionOptions) {
        guard let scene = scene as? UIWindowScene,
              let terminal = try? TerminalSession(transport: transport) else { return }
        let screen = TerminalController(session: terminal)
        #if !KHOR_SIM_TEST
        screen.onRetry = { [weak transport] in transport?.retry() }
        transport.onStatus = { [weak screen] next in screen?.displayStatus(next) }
        #endif
        terminal.setActive(false)
        controller = screen
        window = UIWindow(windowScene: scene)
        window?.rootViewController = screen
        window?.makeKeyAndVisible()
    }

    func sceneWillResignActive(_ scene: UIScene) {
        #if !KHOR_SIM_TEST
        transport.sceneInactive()
        #endif
        controller?.session.setActive(false)
    }

    func sceneDidBecomeActive(_ scene: UIScene) {
        controller?.session.setActive(true)
        #if !KHOR_SIM_TEST
        if started && transport.status == .unavailable { transport.retry() }
        #endif
        guard !started, let controller else { return }
        started = true
        #if KHOR_SIM_TEST && targetEnvironment(simulator)
        Task { await runTests(controller: controller, transport: transport) }
        #else
        transport.start(controller.session)
        #if KHOR_REMOTE_TEST && targetEnvironment(simulator)
        Task { await runRemoteTests(controller: controller, transport: transport) }
        #endif
        #endif
    }

    func sceneDidDisconnect(_ scene: UIScene) {
        controller?.session.detach()
        #if !KHOR_SIM_TEST
        transport.stop()
        #endif
        started = false
        controller = nil
        window = nil
    }
}
