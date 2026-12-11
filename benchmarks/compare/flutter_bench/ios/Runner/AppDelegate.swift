import Flutter
import UIKit

@main
@objc class AppDelegate: FlutterAppDelegate, FlutterImplicitEngineDelegate {
  override func application(
    _ application: UIApplication,
    didFinishLaunchingWithOptions launchOptions: [UIApplication.LaunchOptionsKey: Any]?
  ) -> Bool {
    ScionFrameProbe.shared.start(framework: "flutter")
    return super.application(application, didFinishLaunchingWithOptions: launchOptions)
  }

  func didInitializeImplicitFlutterEngine(_ engineBridge: FlutterImplicitEngineBridge) {
    GeneratedPluginRegistrant.register(with: engineBridge.pluginRegistry)
  }
}

// MARK: - ScionFrameProbe (benchmarks/compare/ios_probe/ScionFrameProbe.swift; keep copies identical)
//
// The presented-frame probe all three benchmark apps share: a main-run-loop `CADisplayLink`
// recording the interval between consecutive vsync callbacks, the same definition Scion's
// telemetry uses (`FrameSample::actual_dt_us`; dropped when > 1.15x the frame budget). A main
// thread busy drawing delays the callback, so UIKit / CoreAnimation cost on the main thread is
// counted, not just JS- or Dart-thread ticks. Scenario and seconds come from the
// `SCION_BENCH` / `SCION_BENCH_REPORT_SECONDS` environment or launch arguments; the result goes to
// stderr (device console) and to http://127.0.0.1:9898 (Simulator collector).
import QuartzCore

final class ScionFrameProbe: NSObject {
  static let shared = ScionFrameProbe()
  private var link: CADisplayLink?
  private var last: CFTimeInterval = 0
  private var recording = false
  private var intervals: [Double] = []
  private var budgets: [Double] = []
  private var framework = ""
  private var scenario = ""

  func start(framework: String) {
    let env = ProcessInfo.processInfo.environment
    let defaults = UserDefaults.standard
    guard let scenario = env["SCION_BENCH"] ?? defaults.string(forKey: "SCION_BENCH") else { return }
    let seconds = Double(env["SCION_BENCH_REPORT_SECONDS"] ?? defaults.string(forKey: "SCION_BENCH_SECONDS") ?? "") ?? 10
    self.framework = framework
    self.scenario = scenario
    let link = CADisplayLink(target: self, selector: #selector(tick(_:)))
    if #available(iOS 15.0, *) {
      link.preferredFrameRateRange = CAFrameRateRange(minimum: 60, maximum: 120, preferred: 120)
    }
    link.add(to: .main, forMode: .common)
    self.link = link
    DispatchQueue.main.asyncAfter(deadline: .now() + 2) { self.recording = true }
    DispatchQueue.main.asyncAfter(deadline: .now() + 2 + seconds) { self.report() }
  }

  @objc private func tick(_ link: CADisplayLink) {
    if recording && last > 0 {
      intervals.append((link.timestamp - last) * 1000)
      budgets.append((link.targetTimestamp - link.timestamp) * 1000)
    }
    last = link.timestamp
  }

  private static func percentiles(_ values: [Double]) -> [String: Double] {
    let s = values.sorted()
    func at(_ p: Double) -> Double {
      guard !s.isEmpty else { return 0 }
      return s[min(s.count - 1, max(0, Int((p * Double(s.count)).rounded(.up)) - 1))]
    }
    return ["p50": at(0.5), "p95": at(0.95), "p99": at(0.99), "p999": at(0.999)]
  }

  private func report() {
    recording = false
    link?.invalidate()
    let budget = budgets.sorted().dropFirst(budgets.count / 2).first ?? 16.667
    let summary: [String: Any] = [
      "framework": framework,
      "scenario": scenario,
      "probe": "CADisplayLink",
      "hz": Int((1000 / budget).rounded()),
      "frames": intervals.count,
      "interval_ms": ScionFrameProbe.percentiles(intervals),
      "dropped": intervals.filter { $0 > budget * 1.15 }.count,
    ]
    guard let data = try? JSONSerialization.data(withJSONObject: summary),
          let json = String(data: data, encoding: .utf8) else { return }
    let line = "SCION_FRAMES \(json)\n"
    NSLog("%@", line)
    FileHandle.standardError.write(line.data(using: .utf8)!)
    var request = URLRequest(url: URL(string: "http://127.0.0.1:9898/")!)
    request.httpMethod = "POST"
    request.httpBody = line.data(using: .utf8)
    URLSession.shared.dataTask(with: request).resume()
  }
}
