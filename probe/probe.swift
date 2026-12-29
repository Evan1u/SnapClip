import Foundation
import Vision
import AppKit
let dir = CommandLine.arguments[1]
func ints(_ b: CGRect, _ w: Double, _ h: Double) -> [Double] {
  [b.minX*w, (1-b.maxY)*h, b.width*w, b.height*h].map { ($0*10).rounded()/10 }
}
print("OS", ProcessInfo.processInfo.operatingSystemVersionString)
for f in try! FileManager.default.contentsOfDirectory(atPath: dir).sorted() where f.hasSuffix(".png") {
  let data = try! Data(contentsOf: URL(fileURLWithPath: dir + "/" + f))
  let rep = NSBitmapImageRep(data: data)!
  let (w, h) = (Double(rep.pixelsWide), Double(rep.pixelsHigh))
  for corr in [true, false] {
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
      out.append([c.string, ints(o.boundingBox, w, h), Double(c.confidence), parts])
    }
    let j = try! JSONSerialization.data(withJSONObject: out, options: [.withoutEscapingSlashes])
    print("PROBE \(f) \(corr ? "corr" : "raw") \(Int(w)) \(Int(h)) " + String(data: j, encoding: .utf8)!)
  }
}
