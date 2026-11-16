import UIKit
import ImageIO

final class LoadedImage {
    let image: UIImage
    let natural: CGSize
    let decodedOnMain: Bool
    init(image: UIImage, natural: CGSize, decodedOnMain: Bool) {
        self.image = image; self.natural = natural; self.decodedOnMain = decodedOnMain
    }
    var bytes: Int { image.cgImage.map { $0.bytesPerRow * $0.height } ?? 0 }
}
// URLSession owns HTTP reuse. Main owns interests; the decode queue owns only immutable work.
final class ImageLoader {
    struct Demand {
        let pixels: CGSize
        let fit: UInt32
        let scale: CGFloat
        let done: (Result<LoadedImage, Error>) -> Void
    }
    final class Flight {
        var task: URLSessionDataTask?
        var demands: [UUID: Demand] = [:]
    }
    let session: URLSession
    private let worker = DispatchQueue(label: "exact.image.decode", qos: .userInitiated)
    private var flights: [URL: Flight] = [:]
    private var decoded: [NSString: LoadedImage] = [:]
    private var decodedOrder: [NSString] = []
    private(set) var decodedBytes = 0
    let decodedLimit: Int
    private var unboundedSeed: Bool {
#if DEVELOPMENT
        return seed == "image-cache-over-budget"
#else
        return false
#endif
    }
    private func remember(_ image: LoadedImage, _ key: NSString) {
        if let old = decoded.removeValue(forKey: key) { decodedBytes -= old.bytes; decodedOrder.removeAll { $0 == key } }
        guard image.bytes <= decodedLimit || unboundedSeed else { return }
        while !unboundedSeed, decodedBytes + image.bytes > decodedLimit, !decodedOrder.isEmpty {
            if let old = decoded.removeValue(forKey: decodedOrder.removeFirst()) { decodedBytes -= old.bytes }
        }
        decoded[key] = image; decodedOrder.append(key); decodedBytes += image.bytes
    }
    private func key(_ url: URL, _ pixels: CGSize, _ fit: UInt32) -> NSString {
        "\(url.absoluteString):\(pixels.width)x\(pixels.height):\(fit)" as NSString
    }
#if DEVELOPMENT
    var seed = ""
    private(set) var requests = 0
    private(set) var requestCounts: [String: Int] = [:]
    private(set) var decodeMain = false
#endif
    init(decodedLimit: Int = 32 * 1024 * 1024) {
        precondition(decodedLimit > 0); self.decodedLimit = decodedLimit
        let config = URLSessionConfiguration.default
        config.urlCache = URLCache(memoryCapacity: 0, diskCapacity: 64 * 1024 * 1024, diskPath: "exact-images")
        config.requestCachePolicy = .useProtocolCachePolicy
        session = URLSession(configuration: config)
    }
    deinit { session.invalidateAndCancel() }
    @discardableResult func load(_ url: URL, pixels: CGSize, fit: UInt32, scale: CGFloat = 1,
                                done: @escaping (Result<LoadedImage, Error>) -> Void) -> UUID {
        dispatchPrecondition(condition: .onQueue(.main))
        let ticket = UUID(), demand = Demand(pixels: pixels, fit: fit, scale: scale, done: done)
        if let cached = decoded[key(url, pixels, fit)] { done(.success(cached)); return ticket }
        if let flight = flights[url] {
#if DEVELOPMENT
            if seed == "image-duplicate-request" { requests += 1; requestCounts[url.absoluteString, default: 0] += 1; session.dataTask(with: url).resume() }
#endif
            flight.demands[ticket] = demand; return ticket
        }
        let flight = Flight(); flight.demands[ticket] = demand; flights[url] = flight
#if DEVELOPMENT
        requests += 1; requestCounts[url.absoluteString, default: 0] += 1
#endif
        flight.task = session.dataTask(with: url) { [weak self, weak flight] data, response, error in
            DispatchQueue.main.async {
                guard let self = self, let flight = flight, self.flights[url] === flight else { return }
                self.flights.removeValue(forKey: url)
                let demands = Array(flight.demands.values)
                let status = (response as? HTTPURLResponse)?.statusCode ?? 200
                let statusError = (200..<300).contains(status) ? nil : NSError(domain: "image HTTP \(status)", code: status)
                guard error == nil, let data = data else {
                    demands.forEach { $0.done(.failure(error ?? statusError ?? NSError(domain: "image has no bytes", code: 1))) }; return
                }
                let work = {
                    // A source shared at the same displayed size is decoded once in this completion.
                    var results: [String: Result<LoadedImage, Error>] = [:]
                    for demand in demands {
                        let key = "\(demand.pixels.width)x\(demand.pixels.height):\(demand.fit)"
                        let result = results[key] ?? Result { try Self.decode(data, pixels: demand.pixels, fit: demand.fit, scale: demand.scale) }.mapError { statusError ?? $0 }
#if DEVELOPMENT
                        let accepted = self.seed == "image-status-refused" && statusError != nil ? Result<LoadedImage, Error>.failure(statusError!) : result
#else
                        let accepted = result
#endif
                        results[key] = accepted
                        DispatchQueue.main.async {
#if DEVELOPMENT
                            if case .success(let image) = accepted { self.decodeMain = self.decodeMain || image.decodedOnMain }
#endif
                            if case .success(let loaded) = accepted { self.remember(loaded, self.key(url, demand.pixels, demand.fit)) }
                            demand.done(accepted)
                        }
                    }
                }
#if DEVELOPMENT
                if self.seed == "image-decode-main" { work() } else { self.worker.async(execute: work) }
#else
                self.worker.async(execute: work)
#endif
            }
        }
        flight.task?.resume()
        return ticket
    }
    func cancel(_ url: URL, _ ticket: UUID) {
        dispatchPrecondition(condition: .onQueue(.main))
        guard let flight = flights[url] else { return }
        flight.demands.removeValue(forKey: ticket)
        if flight.demands.isEmpty { flight.task?.cancel(); flights.removeValue(forKey: url) }
    }
    func loadAsset(_ name: String, pixels: CGSize, done: @escaping (Result<LoadedImage, Error>) -> Void) {
        worker.async {
            let result: Result<LoadedImage, Error> = Result {
                guard let image = UIImage(named: name), let prepared = image.preparingThumbnail(of: CGSize(width: min(pixels.width, image.size.width * image.scale), height: min(pixels.height, image.size.height * image.scale))), let cg = prepared.cgImage else { throw NSError(domain: "bundled image \(name) is missing", code: 1) }
                return LoadedImage(image: UIImage(cgImage: cg, scale: CGFloat(cg.width) / image.size.width, orientation: .up).withRenderingMode(image.renderingMode), natural: image.size, decodedOnMain: Thread.isMainThread)
            }
            DispatchQueue.main.async { done(result) }
        }
    }
    static func decode(_ data: Data, pixels: CGSize, fit: UInt32, scale: CGFloat) throws -> LoadedImage {
        guard let source = CGImageSourceCreateWithData(data as CFData, [kCGImageSourceShouldCache: false] as CFDictionary),
              let props = CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as? [CFString: Any],
              let width = props[kCGImagePropertyPixelWidth] as? CGFloat,
              let height = props[kCGImagePropertyPixelHeight] as? CGFloat, width > 0, height > 0 else {
            throw NSError(domain: "image header cannot be decoded", code: 1)
        }
        let orientation = (props[kCGImagePropertyOrientation] as? Int) ?? 1
        let natural = orientation >= 5 ? CGSize(width: height, height: width) : CGSize(width: width, height: height)
        let x = pixels.width / natural.width, y = pixels.height / natural.height
        let factor = fit == 4 ? 1 : min(1, fit == 2 || fit == 5 ? min(x, y) : max(x, y))
        let longest = max(1, ceil(max(natural.width, natural.height) * factor))
        guard let cg = CGImageSourceCreateThumbnailAtIndex(source, 0, [
            kCGImageSourceCreateThumbnailFromImageAlways: true,
            kCGImageSourceCreateThumbnailWithTransform: true,
            kCGImageSourceShouldCacheImmediately: true,
            kCGImageSourceThumbnailMaxPixelSize: longest] as CFDictionary) else {
            throw NSError(domain: "image pixels cannot be decoded", code: 1)
        }
        if fit == 4 {
            // No scaling: crop the natural image before retaining only the visible pixel backing.
            let size = CGSize(width: min(natural.width, pixels.width / scale), height: min(natural.height, pixels.height / scale))
            let rect = CGRect(x: (natural.width-size.width)/2, y: (natural.height-size.height)/2, width: size.width, height: size.height).integral
            guard let crop = cg.cropping(to: rect), let context = CGContext(data: nil, width: max(1,Int(ceil(size.width*scale))), height: max(1,Int(ceil(size.height*scale))), bitsPerComponent: 8, bytesPerRow: 0, space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else { throw NSError(domain: "image crop cannot be allocated", code: 1) }
            context.draw(crop, in: CGRect(x: 0,y: 0,width: context.width,height: context.height))
            guard let visible = context.makeImage() else { throw NSError(domain: "image crop cannot be retained", code: 1) }
            return LoadedImage(image: UIImage(cgImage: visible, scale: scale, orientation: .up).withRenderingMode(.alwaysOriginal), natural: natural, decodedOnMain: Thread.isMainThread)
        }
        // Logical dimensions stay natural when scale-down selects center.
        let image = UIImage(cgImage: cg, scale: CGFloat(cg.width) / natural.width, orientation: .up).withRenderingMode(.alwaysOriginal)
        return LoadedImage(image: image, natural: natural, decodedOnMain: Thread.isMainThread)
    }
}
