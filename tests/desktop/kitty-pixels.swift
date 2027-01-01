// Inspect only the fixture's owned QA renders. Each primary covers two source
// pixels so filtering or backing scale changes can soften the edges.
import CoreGraphics
import Foundation
import ImageIO

func markerRows(_ path: String) -> Int {
    let url = URL(fileURLWithPath: path)
    guard let source = CGImageSourceCreateWithURL(url as CFURL, nil),
          let image = CGImageSourceCreateImageAtIndex(source, 0, nil),
          let space = CGColorSpace(name: CGColorSpace.sRGB),
          let canvas = CGContext(data: nil, width: image.width, height: image.height,
                                 bitsPerComponent: 8, bytesPerRow: image.width * 4, space: space,
                                 bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue |
                                     CGBitmapInfo.byteOrder32Big.rawValue),
          let data = canvas.data else { fatalError("Missing QA render") }
    canvas.draw(image, in: CGRect(x: 0, y: 0, width: image.width, height: image.height))
    let pixels = data.assumingMemoryBound(to: UInt8.self)
    var matches = 0
    for y in 0..<image.height {
        var channel = 0, run = 0, first = 0
        for x in 0..<image.width {
            let p = pixels.advanced(by: 4 * (image.width * y + x))
            if channel > 0 && x - first > 240 { channel = 0; run = 0 }
            guard p[channel] > 210, p[(channel + 1) % 3] < 65,
                  p[(channel + 2) % 3] < 65 else { run = 0; continue }
            run += 1
            if run == 4 {
                if channel == 0 { first = x }
                channel += 1
                run = 0
                if channel == 3 { matches += 1; break }
            }
        }
    }
    return matches
}

precondition(CommandLine.arguments.count == 3)
let visible = markerRows(CommandLine.arguments[1])
let deleted = markerRows(CommandLine.arguments[2])
print("Kitty RGB marker rows before deletion \(visible), after deletion \(deleted)")
precondition(visible >= 8 && deleted == 0)
