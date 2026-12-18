// Reads text in pictures with macOS Vision (on this machine, no network).
// Usage: ocr <image>...   prints one JSON object per image: {"path", "texts": [{"text", "confidence", "box": [x, y, w, h]}]}
// box is in fractions of the picture, top-left origin.
import Foundation
import Vision
import AppKit

for path in CommandLine.arguments.dropFirst() {
    var texts: [[String: Any]] = []
    var problem: String? = nil
    if let image = NSImage(contentsOfFile: path), let cg = image.cgImage(forProposedRect: nil, context: nil, hints: nil) {
        let request = VNRecognizeTextRequest()
        request.recognitionLevel = .accurate
        request.recognitionLanguages = ["ja-JP", "en-US"]
        request.usesLanguageCorrection = false
        do {
            try VNImageRequestHandler(cgImage: cg, options: [:]).perform([request])
            for o in request.results ?? [] {
                guard let top = o.topCandidates(1).first else { continue }
                let b = o.boundingBox
                texts.append(["text": top.string, "confidence": Double(top.confidence),
                              "box": [Double(b.minX), Double(1 - b.maxY), Double(b.width), Double(b.height)]])
            }
        } catch { problem = "\(error)" }
    } else { problem = "cannot read the picture" }
    var row: [String: Any] = ["path": path, "texts": texts]
    if let p = problem { row["error"] = p }
    let data = try! JSONSerialization.data(withJSONObject: row, options: [])
    print(String(data: data, encoding: .utf8)!)
}
