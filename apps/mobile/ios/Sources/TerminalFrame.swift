import Foundation
import CoreGraphics

enum TerminalError: Error {
    case rejected(Int32)
    case invalidFrame
    case staleBinding
    case disconnected
    case inputQueueFull
    case inputTooLarge
}

func requireSuccess(_ code: Int32) throws {
    guard code == KHOR_MOBILE_OK else { throw TerminalError.rejected(code) }
}

/// A complete immutable viewport. Partial pages never reach the UIKit renderer.
struct TerminalFrame {
    struct Cell {
        let x, y, width: Int
        let foreground, background: UInt32
        let text: String
        let bold, cursor: Bool
    }

    let generation: UInt64
    let columns, lines: Int
    let applicationCursor, bracketedPaste, alternateScreen: Bool
    let cells: [Cell]

    struct Sprite {
        let plane: UInt32
        let image: CGImage
        let source, target: CGRect
    }
    let sprites: [Sprite]
    let textures: [UInt64: CGImage]

    private static func readImage(handle: UInt64, authority: UInt64, generation: UInt64,
                                  index: UInt32, info: KhorMobileImage) throws -> CGImage {
        let width = Int(info.width), height = Int(info.height)
        guard (1...4096).contains(width), (1...4096).contains(height),
              width * height <= 2_500_000 else { throw TerminalError.invalidFrame }
        let size = width * height * 4
        var bytes = Data(capacity: size)
        var number: UInt32 = 0
        while bytes.count < size {
            var page = khor_mobile_image_page(handle, authority, generation, index, number)
            try requireSuccess(page.code)
            let n = Int(page.count)
            guard n == min(MemoryLayout.size(ofValue: page.bytes), size - bytes.count)
            else { throw TerminalError.invalidFrame }
            withUnsafeBytes(of: &page.bytes) { bytes.append(contentsOf: $0.prefix(n)) }
            number += 1
        }
        guard let provider = CGDataProvider(data: bytes as CFData),
              let image = CGImage(width: width, height: height, bitsPerComponent: 8,
                bitsPerPixel: 32, bytesPerRow: width * 4, space: CGColorSpaceCreateDeviceRGB(),
                bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.last.rawValue), provider: provider,
                decode: nil, shouldInterpolate: true, intent: .defaultIntent)
        else { throw TerminalError.invalidFrame }
        return image
    }

    init(handle: UInt64, authority: UInt64, dark: Bool, previous: TerminalFrame? = nil) throws {
        let frame = khor_mobile_frame(handle, authority, dark ? 1 : 0)
        try requireSuccess(frame.code)
        guard frame.generation != 0, frame.byte_count <= 4 * 1024 * 1024,
              (2...512).contains(frame.columns), (1...256).contains(frame.lines)
        else { throw TerminalError.invalidFrame }
        generation = frame.generation
        columns = Int(frame.columns)
        lines = Int(frame.lines)
        applicationCursor = frame.flags & 1 != 0
        bracketedPaste = frame.flags & 2 != 0
        alternateScreen = frame.flags & 4 != 0
        var bytes = Data()
        bytes.reserveCapacity(Int(frame.byte_count))
        var index: UInt32 = 0
        while bytes.count < Int(frame.byte_count) {
            var page = khor_mobile_frame_page(handle, authority, frame.generation, index)
            try requireSuccess(page.code)
            let count = Int(page.count)
            guard count == min(MemoryLayout.size(ofValue: page.bytes), Int(frame.byte_count) - bytes.count)
            else { throw TerminalError.invalidFrame }
            withUnsafeBytes(of: &page.bytes) { bytes.append(contentsOf: $0.prefix(count)) }
            index += 1
        }
        cells = try Self.decode(bytes, columns: columns, lines: lines)
        let count = frame.flags >> 8
        guard count <= 512 else { throw TerminalError.invalidFrame }
        var visible = [Sprite]()
        var cache = [UInt64: CGImage]()
        for i in 0..<count {
            let info = khor_mobile_image(handle, authority, frame.generation, i)
            try requireSuccess(info.code)
            let image: CGImage
            if let existing = cache[info.pixels_id] ?? previous?.textures[info.pixels_id] {
                image = existing
            } else {
                image = try Self.readImage(handle: handle, authority: authority, generation: frame.generation,
                                           index: i, info: info)
            }
            cache[info.pixels_id] = image
            visible.append(Sprite(plane: info.plane, image: image,
                source: CGRect(x: CGFloat(info.sx), y: CGFloat(info.sy),
                               width: CGFloat(info.sw), height: CGFloat(info.sh)),
                target: CGRect(x: CGFloat(info.x), y: CGFloat(info.y),
                               width: CGFloat(info.w), height: CGFloat(info.h))))
        }
        sprites = visible
        textures = cache
    }

    static func decode(_ bytes: Data, columns: Int, lines: Int) throws -> [Cell] {
        try bytes.withUnsafeBytes { raw in
            var cells: [Cell] = []
            var i = 0
            func u16(_ offset: Int) -> Int {
                Int(UInt16(littleEndian: raw.loadUnaligned(fromByteOffset: i + offset, as: UInt16.self)))
            }
            func u32(_ offset: Int) -> UInt32 {
                UInt32(littleEndian: raw.loadUnaligned(fromByteOffset: i + offset, as: UInt32.self))
            }
            while i < raw.count {
                guard raw.count - i >= 16 else { throw TerminalError.invalidFrame }
                let y = u16(0), x = u16(2), width = Int(raw[i + 4]), style = raw[i + 5]
                let next = i + 16 + u16(14)
                guard next <= raw.count, cells.count < columns * lines,
                      y < lines, (1...2).contains(width), x + width <= columns,
                      let text = String(bytes: raw[(i + 16)..<next], encoding: .utf8)
                else { throw TerminalError.invalidFrame }
                cells.append(Cell(
                    x: x, y: y, width: width, foreground: u32(6), background: u32(10),
                    text: text, bold: style & 1 != 0, cursor: style & 2 != 0
                ))
                i = next
            }
            return cells
        }
    }
}
