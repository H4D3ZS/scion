// iOS half of the `apple-mapkit` plugin. `scion plugin add apple-mapkit` writes it, and every Scion build of the app compiles it.
//
// The parameters of the `map` view are a JSON object, and each may be left out: `latitude`, `longitude` and
// `span_meters` say what it shows, `markers` is a list of `id`, `title`, `latitude` and `longitude`, `style` is
// `standard`, `satellite` or `hybrid`, `shows_user` puts the user on it once the app may know where they are, and
// `name` tells two maps apart in `watch_map`. A new value moves the map; the same one leaves it where the user put it.
// The first thing `watch_map` says is where each map is that was there before.
//
// Do not change a key of the table here alone: the Rust half has the same line, from the plugin catalog.

import Foundation
import MapKit

@objc(ScionPluginAppleMapkit)
public final class ScionPluginAppleMapkit: NSObject {
    static let methods: [String: Work<ScionCall>] = [
        "search call query:text latitude:float? longitude:float? -> places:json[]": .does(search),
        "directions call from_latitude:float from_longitude:float to_latitude:float to_longitude:float walking:bool -> meters:float seconds:float points:json[]": .does(directions),
        "watch_map stream -> map:text event:text marker:text? latitude:float longitude:float span_meters:float": .does { call in
            let id = UUID()
            DispatchQueue.main.async {
                watchers[id] = call
                // It has told nobody yet, and may not say a word again: with the display off nothing is ever drawn.
                maps.allObjects.forEach { $0.tell("moved", nil, $0.region.center, to: [call]) }
            }
            call.onStop {
                DispatchQueue.main.async { watchers[id] = nil }
                call.pass()
            }
        },
    ]

    static let permissions: [String: (status: Work<ScionCall>, request: Work<ScionCall>)] = [:]
    static let hooks: [String: Work<[String: Any]>] = [:]
    static let views: [String: ScionView] = [
        "map": ScionView(
            make: { params in
                let map = MapView()
                map.show(params)
                return map
            },
            update: { view, params in (view as? MapView)?.show(params) }
        ),
    ]

    fileprivate static var watchers: [UUID: ScionCall] = [:]
    fileprivate static let maps = NSHashTable<MapView>.weakObjects()

    private static func search(_ call: ScionCall) {
        let request = MKLocalSearch.Request()
        request.naturalLanguageQuery = call.text("query")
        if let latitude = call.double("latitude"), let longitude = call.double("longitude") {
            let center = CLLocationCoordinate2D(latitude: latitude, longitude: longitude)
            request.region = MKCoordinateRegion(center: center, latitudinalMeters: 20_000, longitudinalMeters: 20_000)
        }
        let search = MKLocalSearch(request: request)
        call.onStop { search.cancel() }
        search.start { found, error in
            if let error { return refuse(call, error) }
            let places = (found?.mapItems ?? []).map { item -> [String: Any] in
                let at = item.placemark.coordinate
                return ["name": item.name ?? "", "address": item.placemark.title ?? "", "latitude": at.latitude, "longitude": at.longitude]
            }
            call.pass(["places": places])
        }
    }

    private static func directions(_ call: ScionCall) {
        let end = { (which: String) -> MKMapItem in
            let at = CLLocationCoordinate2D(latitude: call.double(which + "_latitude") ?? 0, longitude: call.double(which + "_longitude") ?? 0)
            return MKMapItem(placemark: MKPlacemark(coordinate: at))
        }
        let request = MKDirections.Request()
        request.source = end("from")
        request.destination = end("to")
        request.transportType = call.bool("walking") == true ? .walking : .automobile
        let directions = MKDirections(request: request)
        call.onStop { directions.cancel() }
        directions.calculate { found, error in
            if let error { return refuse(call, error) }
            guard let route = found?.routes.first else { return call.fail("no_route", "there is no way between them") }
            var points = [CLLocationCoordinate2D](repeating: CLLocationCoordinate2D(), count: route.polyline.pointCount)
            route.polyline.getCoordinates(&points, range: NSRange(location: 0, length: points.count))
            call.pass([
                "meters": route.distance, "seconds": route.expectedTravelTime,
                "points": points.map { ["latitude": $0.latitude, "longitude": $0.longitude] },
            ])
        }
    }

    /// Nothing found is an answer. A server that did not answer says nothing about the place.
    private static func refuse(_ call: ScionCall, _ error: Error) {
        switch (error as? MKError)?.code {
        case .placemarkNotFound: call.fail("not_found", "nothing was found")
        case .directionsNotFound: call.fail("no_route", "there is no way between them")
        default: call.fail("maps", error.localizedDescription)
        }
    }
}

private final class MapView: MKMapView, MKMapViewDelegate {
    private final class Marker: MKPointAnnotation { var id = "" }
    private var name = ""
    private var place: [Double]?

    func show(_ params: String) {
        delegate = self
        ScionPluginAppleMapkit.maps.add(self)
        let params = (try? JSONSerialization.jsonObject(with: Data(params.utf8))) as? [String: Any] ?? [:]
        let number = { (from: [String: Any], key: String) in (from[key] as? NSNumber)?.doubleValue }
        name = params["name"] as? String ?? ""
        showsUserLocation = params["shows_user"] as? Bool ?? false
        switch params["style"] as? String {
        case "satellite": mapType = .satellite
        case "hybrid": mapType = .hybrid
        default: mapType = .standard
        }
        if let latitude = number(params, "latitude"), let longitude = number(params, "longitude") {
            let span = number(params, "span_meters") ?? 1_000
            if place != [latitude, longitude, span] {
                let center = CLLocationCoordinate2D(latitude: latitude, longitude: longitude)
                setRegion(MKCoordinateRegion(center: center, latitudinalMeters: span, longitudinalMeters: span), animated: place != nil)
                place = [latitude, longitude, span]
            }
        }
        removeAnnotations(annotations.filter { $0 is Marker })
        for marker in params["markers"] as? [[String: Any]] ?? [] {
            let pin = Marker()
            pin.id = marker["id"] as? String ?? ""
            pin.title = marker["title"] as? String
            pin.coordinate = CLLocationCoordinate2D(latitude: number(marker, "latitude") ?? 0, longitude: number(marker, "longitude") ?? 0)
            addAnnotation(pin)
        }
    }

    fileprivate func tell(_ event: String, _ marker: String? = nil, _ at: CLLocationCoordinate2D, to listeners: [ScionCall]? = nil) {
        let meters = region.span.latitudeDelta * 111_320
        (listeners ?? Array(ScionPluginAppleMapkit.watchers.values)).forEach {
            $0.event([
                "map": name, "event": event, "marker": orNull(marker),
                "latitude": at.latitude, "longitude": at.longitude, "span_meters": meters,
            ])
        }
    }

    func mapView(_: MKMapView, regionDidChangeAnimated _: Bool) { tell("moved", nil, region.center) }
    func mapViewDidFinishRenderingMap(_: MKMapView, fullyRendered: Bool) { if fullyRendered { tell("drawn", nil, region.center) } }
    func mapView(_: MKMapView, didSelect view: MKAnnotationView) {
        if let pin = view.annotation as? Marker { tell("marker", pin.id, pin.coordinate) }
    }
}
