// Makes a person mask for a portrait, using macOS Vision (runs on this Mac).
// Usage: swift tools/cutout.swift web/portrait/female.png web/portrait/female_mask.png
import CoreImage
import Foundation
import Vision

let args = CommandLine.arguments
guard args.count == 3 else { print("usage: cutout.swift input.png mask.png"); exit(2) }
let input = URL(fileURLWithPath: args[1])
let output = URL(fileURLWithPath: args[2])

let request = VNGenerateForegroundInstanceMaskRequest()
let handler = VNImageRequestHandler(url: input)
try handler.perform([request])
guard let result = request.results?.first else { print("no person found"); exit(1) }
let buffer = try result.generateScaledMaskForImage(forInstances: result.allInstances, from: handler)
let mask = CIImage(cvPixelBuffer: buffer)
try CIContext().writePNGRepresentation(
    of: mask, to: output, format: .L8, colorSpace: CGColorSpace(name: CGColorSpace.linearGray)!)
