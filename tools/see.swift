// Watches the camera and prints where your face is, a few times a second, as one
// line of JSON: {"x":0.5,"y":0.4} (0..1 from the top left of the picture) or {}.
// Uses macOS Vision on this Mac. No picture is saved or sent anywhere.
// Quits when stdin closes. `see picture.png` checks one picture instead.
import AVFoundation
import Vision

func report(_ handler: VNImageRequestHandler) {
    let request = VNDetectFaceRectanglesRequest()
    try? handler.perform([request])
    // the nearest face is the biggest one
    if let face = request.results?.max(by: { $0.boundingBox.width < $1.boundingBox.width }) {
        let box = face.boundingBox  // measured from the bottom left
        print(String(format: "{\"x\":%.3f,\"y\":%.3f}", box.midX, 1 - box.midY))
    } else {
        print("{}")
    }
    fflush(stdout)
}

func fail(_ message: String) -> Never {
    FileHandle.standardError.write("camera: \(message)\n".data(using: .utf8)!)
    exit(1)
}

if CommandLine.arguments.count > 1 {
    report(VNImageRequestHandler(url: URL(fileURLWithPath: CommandLine.arguments[1])))
    exit(0)
}

final class Watcher: NSObject, AVCaptureVideoDataOutputSampleBufferDelegate {
    var last = Date.distantPast
    func captureOutput(_: AVCaptureOutput, didOutput sample: CMSampleBuffer, from _: AVCaptureConnection) {
        // five looks a second are plenty, and easy on the processor
        guard Date().timeIntervalSince(last) > 0.2, let frame = CMSampleBufferGetImageBuffer(sample) else { return }
        last = Date()
        report(VNImageRequestHandler(cvPixelBuffer: frame))
    }
}

let watcher = Watcher()
let session = AVCaptureSession()
AVCaptureDevice.requestAccess(for: .video) { allowed in
    guard allowed else { fail("not allowed (System Settings > Privacy & Security > Camera)") }
    guard let camera = AVCaptureDevice.default(for: .video),
          let input = try? AVCaptureDeviceInput(device: camera) else { fail("none found") }
    session.sessionPreset = .vga640x480
    session.addInput(input)
    let output = AVCaptureVideoDataOutput()
    output.setSampleBufferDelegate(watcher, queue: DispatchQueue(label: "see"))
    session.addOutput(output)
    session.startRunning()
}
DispatchQueue.global().async {
    while readLine() != nil {}
    exit(0)
}
dispatchMain()
