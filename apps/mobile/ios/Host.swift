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

#if KHOR_SIM_TEST || KHOR_REMOTE_TEST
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

#else
final class TerminalScene: UIResponder, UIWindowSceneDelegate {
    var window: UIWindow?
    private var tasks: TaskListController?
    #if (KHOR_TASK_TEST || KHOR_ENROLL_TEST || KHOR_APPROVAL_TEST || KHOR_DETACHED_TEST) && targetEnvironment(simulator)
    private var started = false
    #endif

    func scene(_ scene: UIScene, willConnectTo session: UISceneSession, options: UIScene.ConnectionOptions) {
        guard let scene = scene as? UIWindowScene else { return }
        let list = TaskListController(style: .insetGrouped)
        tasks = list
        let navigation = UINavigationController(rootViewController: list)
        navigation.delegate = list
        window = UIWindow(windowScene: scene)
        window?.rootViewController = navigation
        window?.makeKeyAndVisible()
    }

    func sceneWillResignActive(_ scene: UIScene) { tasks?.active(false) }

    func sceneDidBecomeActive(_ scene: UIScene) {
        tasks?.active(true)
        #if (KHOR_TASK_TEST || KHOR_ENROLL_TEST || KHOR_APPROVAL_TEST || KHOR_DETACHED_TEST) && targetEnvironment(simulator)
        guard !started, let tasks else { return }
        started = true
        #if KHOR_APPROVAL_TEST
        Task { await runApprovalTests(tasks) }
        #elseif KHOR_DETACHED_TEST
        Task { await runDetachedTests(tasks) }
        #elseif KHOR_ENROLL_TEST
        Task { await runEnrollmentTests(tasks) }
        #else
        Task { await runTaskTests(tasks) }
        #endif
        #endif
    }

    func sceneDidDisconnect(_ scene: UIScene) {
        tasks?.active(false)
        tasks?.releaseTerminal()
        tasks = nil
        window = nil
    }
}
#endif
