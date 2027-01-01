import UIKit

extension UIColor {
    convenience init(token value: UInt32) {
        self.init(red: CGFloat(value >> 24) / 255, green: CGFloat((value >> 16) & 255) / 255,
                  blue: CGFloat((value >> 8) & 255) / 255, alpha: CGFloat(value & 255) / 255)
    }
}

/// UIKit owns the backing store. libghostty-vt owns all terminal state.
final class TerminalCanvas: UIView {
    private(set) var viewport: TerminalFrame?
    private(set) var cellSize = CGSize.zero
    private var regular = UIFont.preferredFont(forTextStyle: .body)
    private var bold = UIFont.preferredFont(forTextStyle: .body)
    private var colors = [UInt32: UIColor]()
    private var tokens = khor_mobile_theme(0, 0)
    private var scrollRemainder: CGFloat = 0
    var onScroll: ((Int32) -> Void)?

    override init(frame: CGRect) {
        super.init(frame: frame)
        isOpaque = true
        contentMode = .redraw
        isAccessibilityElement = true
        accessibilityLabel = "终端"
        addGestureRecognizer(UIPanGestureRecognizer(target: self, action: #selector(pan)))
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError() }

    func configure(_ theme: KhorMobileTheme) {
        tokens = theme
        colors.removeAll(keepingCapacity: true)
        backgroundColor = UIColor(token: theme.canvas)
        let size = UIFontMetrics(forTextStyle: .body).scaledValue(for: CGFloat(theme.body))
        regular = .monospacedSystemFont(ofSize: size, weight: .regular)
        bold = .monospacedSystemFont(ofSize: size, weight: .bold)
        cellSize = CGSize(width: ("M" as NSString).size(withAttributes: [.font: regular]).width,
                          height: ceil(regular.lineHeight))
        setNeedsDisplay()
    }

    func display(_ frame: TerminalFrame) {
        viewport = frame
        isHidden = false
        setNeedsDisplay()
    }

    func clear() {
        // Invalidate the backing image synchronously, before iOS snapshots the app.
        isHidden = true
        layer.contents = nil
        viewport = nil
        scrollRemainder = 0
        colors.removeAll(keepingCapacity: true)
    }

    @objc private func pan(_ gesture: UIPanGestureRecognizer) {
        guard cellSize.height > 0 else { return }
        if gesture.state == .began { scrollRemainder = 0 }
        scrollRemainder += gesture.translation(in: self).y
        gesture.setTranslation(.zero, in: self)
        let lines = Int32(scrollRemainder / cellSize.height)
        guard lines != 0 else { return }
        scrollRemainder -= CGFloat(lines) * cellSize.height
        onScroll?(-lines)
    }

    private func color(_ value: UInt32) -> UIColor {
        if let cached = colors[value] { return cached }
        let result = UIColor(token: value)
        if colors.count < 256 { colors[value] = result }
        return result
    }

    override func draw(_ rect: CGRect) {
        color(tokens.canvas).setFill()
        UIRectFill(rect)
        guard let viewport else { return }
        func drawImages(_ plane: UInt32) {
            for sprite in viewport.sprites where sprite.plane == plane {
                let target = sprite.target.applying(CGAffineTransform(scaleX: cellSize.width, y: cellSize.height))
                guard target.intersects(rect), let crop = sprite.image.cropping(to: sprite.source)
                else { continue }
                UIImage(cgImage: crop).draw(in: target)
            }
        }
        drawImages(0)
        for cell in viewport.cells {
            let box = CGRect(x: CGFloat(cell.x) * cellSize.width, y: CGFloat(cell.y) * cellSize.height,
                             width: CGFloat(cell.width) * cellSize.width, height: cellSize.height)
            guard box.intersects(rect) else { continue }
            if cell.background != tokens.canvas || cell.cursor {
                color(cell.cursor ? tokens.accent : cell.background).setFill()
                UIRectFill(box)
            }
        }
        drawImages(1)
        for cell in viewport.cells where !cell.text.isEmpty {
            let box = CGRect(x: CGFloat(cell.x) * cellSize.width, y: CGFloat(cell.y) * cellSize.height,
                             width: CGFloat(cell.width) * cellSize.width, height: cellSize.height)
            if box.intersects(rect) {
                (cell.text as NSString).draw(at: box.origin, withAttributes: [
                    .font: cell.bold ? bold : regular,
                    .foregroundColor: color(cell.cursor ? tokens.canvas : cell.foreground)
                ])
            }
        }
        drawImages(2)
    }
}
