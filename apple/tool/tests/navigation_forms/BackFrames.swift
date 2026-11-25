import AVFoundation
import Foundation

// Read the simulator's presented pixels. Red is the leaving page, blue is the
// preceding page, and yellow marks a fixed point on the preceding page.
@main struct BackFrames {
    static func main() async throws {
        let asset = AVURLAsset(url: URL(fileURLWithPath: CommandLine.arguments[1]))
        guard let track = try await asset.loadTracks(withMediaType: .video).first else {
            throw CocoaError(.fileReadCorruptFile)
        }
        let reader = try AVAssetReader(asset: asset)
        let video = AVAssetReaderTrackOutput(track: track, outputSettings: [
            kCVPixelBufferPixelFormatTypeKey as String: kCVPixelFormatType_32BGRA
        ])
        video.alwaysCopiesSampleData = false
        reader.add(video)
        guard reader.startReading() else { throw reader.error ?? CocoaError(.fileReadCorruptFile) }
        var frames = [[Double]]()
        while let sample = video.copyNextSampleBuffer(), let pixels = sample.imageBuffer {
            CVPixelBufferLockBaseAddress(pixels, .readOnly)
            defer { CVPixelBufferUnlockBaseAddress(pixels, .readOnly) }
            guard let bytes = CVPixelBufferGetBaseAddress(pixels) else { continue }
            let width = CVPixelBufferGetWidth(pixels)
            let height = CVPixelBufferGetHeight(pixels)
            let row = bytes.advanced(by: (height * 55 / 100) * CVPixelBufferGetBytesPerRow(pixels))
                .assumingMemoryBound(to: UInt8.self)
            let photo = bytes.advanced(by: (height * 75 / 100) * CVPixelBufferGetBytesPerRow(pixels))
                .assumingMemoryBound(to: UInt8.self)
            let backing = bytes.advanced(by: (height * 80 / 100) * CVPixelBufferGetBytesPerRow(pixels))
                .assumingMemoryBound(to: UInt8.self)
            var red = 0, blue = 0, yellow = 0, position = 0, green = 0, purple = 0
            for x in 0..<(width / 10) {
                let b = Int(backing[x * 4]), g = Int(backing[x * 4 + 1]), r = Int(backing[x * 4 + 2])
                if r > 90 && b > 105 && r > g + 50 && b > g + 65 { purple += 1 }
            }
            for x in 0..<width {
                let b = Int(row[x * 4]), g = Int(row[x * 4 + 1]), r = Int(row[x * 4 + 2])
                if r > 100 && r > g + 50 && r > b + 50 { red += 1 }
                if b > 80 && b > r + 45 && b > g + 25 { blue += 1 }
                if r > 120 && g > 110 && b < 75 { yellow += 1; position += x }
                let pg = Int(photo[x * 4 + 1])
                if pg > 115 && pg > Int(photo[x * 4]) + 45 && pg > Int(photo[x * 4 + 2]) + 65 { green += 1 }
            }
            let marker = yellow > width / 100 ? Double(position) / (Double(yellow) * Double(width)) : -1
            frames.append([
                sample.presentationTimeStamp.seconds * 1000,
                Double(red) / Double(width), Double(blue) / Double(width), marker, Double(green) / Double(width), Double(purple) / Double(width / 10)
            ])
        }
        guard reader.status == .completed, !frames.isEmpty else {
            throw reader.error ?? CocoaError(.fileReadCorruptFile)
        }
        FileHandle.standardOutput.write(try JSONEncoder().encode(frames))
    }
}
