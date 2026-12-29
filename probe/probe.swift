import Foundation
import Vision
import AppKit
let dir = CommandLine.arguments[1]
func ints(_ b: CGRect, _ w: Double, _ h: Double) -> [Double] {
  [b.minX*w, (1-b.maxY)*h, b.width*w, b.height*h].map { ($0*10).rounded()/10 }
}
print("OS", ProcessInfo.processInfo.operatingSystemVersionString)
for f in try! FileManager.default.contentsOfDirectory(atPath: dir).sorted() where f.hasSuffix(".png") {
  if !["dense.png","grid.png","codes.png","english.png"].contains(f) { continue }
  let first = NSBitmapImageRep(data: try! Data(contentsOf: URL(fileURLWithPath: dir + "/" + f)))!
  for zoom in [1, 2, 3] {
  let ctx = CGContext(data: nil, width: first.pixelsWide*zoom, height: first.pixelsHigh*zoom, bitsPerComponent: 8, bytesPerRow: 0, space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
  ctx.interpolationQuality = .high
  ctx.draw(first.cgImage!, in: CGRect(x: 0, y: 0, width: ctx.width, height: ctx.height))
  let data = NSBitmapImageRep(cgImage: ctx.makeImage()!).representation(using: .png, properties: [:])!
  let rep = NSBitmapImageRep(data: data)!
  let (w, h) = (Double(rep.pixelsWide), Double(rep.pixelsHigh))
  for corr in [false] {
    let r = VNRecognizeTextRequest()
    r.recognitionLevel = .accurate
    r.usesLanguageCorrection = corr
    r.recognitionLanguages = ["zh-Hans", "zh-Hant", "en-US"]
    try! VNImageRequestHandler(data: data, options: [:]).perform([r])
    var out: [[Any]] = []
    for o in r.results ?? [] {
      let c = o.topCandidates(1)[0]
      var parts: [[Any]] = []
      for p in c.string.split(separator: " ") {
        if let b = try? c.boundingBox(for: p.startIndex..<p.endIndex) { parts.append([String(p)] + ints(b.boundingBox, w, h)) }
        else { parts.append([String(p)]) }
      }
      if zoom < 3, f == "dense.png" { parts = c.string.indices.map { i in
        [String(c.string[i])] + ((try? c.boundingBox(for: i..<c.string.index(after: i))).map { ints($0!.boundingBox, w, h) } ?? []) } }
      out.append([c.string, ints(o.boundingBox, w, h), Double(c.confidence), parts])
    }
    let j = try! JSONSerialization.data(withJSONObject: out, options: [.withoutEscapingSlashes])
    print("PROBE \(f) x\(zoom) \(Int(w)) \(Int(h)) " + String(data: j, encoding: .utf8)!)
  }
}
}
