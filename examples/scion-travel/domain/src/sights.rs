//! What there is to go and see: three sights for each city, where they are, and a sentence worth reading about each.
//!
//! The places are real and stand where they are on a map. Prices, opening hours and how long to allow are round figures for a
//! demonstration, and the application says so.

use crate::data::{Attraction, City, Interest};

use Interest::{Adventure, Art, Food, History, Nature, Rest};

/// `(name, kind, tagline, summary, tip, hours, price, minutes, latitude, longitude, interests)`.
type Row = (&'static str, &'static str, &'static str, &'static str, &'static str, &'static str, u32, u32, f64, f64, &'static [Interest]);

const DAYLIGHT: &str = "Always open";
const DAY: &str = "09:00 \u{2013} 18:00, daily";
const MORNING: &str = "07:00 \u{2013} 14:00, closed Sundays";
const LATE: &str = "11:00 \u{2013} 23:00, daily";

/// Three for each city, in the order of the cities.
const ROWS: [Row; 72] = [
    // Lisbon
    ("Bel\u{e9}m Tower", "Landmark", "A fort dressed as a palace", "It has stood at the edge of the Tagus since the 1510s, carved all over with ropes and knots. Ships left from here for places nobody had a map of.", "Walk past the queue to the river side. The best view of it is from outside.", DAY, 9, 60, 38.6916, -9.2160, &[History, Art]),
    ("Ribeira Market", "Market", "Half old market, half dining hall", "Fish and flowers on one side since the 1880s, and long shared tables on the other. Come with somebody who orders differently.", "The market half closes at two. The kitchens go on until midnight.", LATE, 0, 75, 38.7067, -9.1459, &[Food, Rest]),
    ("Senhora do Monte", "Viewpoint", "The highest of the seven hills", "The castle, the bridge and every roof in between, under one row of pines. It is the last place in the city to lose the sun.", "Take tram 28 up and walk down.", DAYLIGHT, 0, 45, 38.7190, -9.1328, &[Nature, Rest]),
    // Porto
    ("Ribeira", "Landmark", "Houses in every colour, down to the water", "The old quarter at the river: narrow lanes with washing across them, and tiles on what is not painted. The iron bridge at its end leads to the wine.", "Leave the front row to the others. The good tables are one lane behind.", DAYLIGHT, 0, 75, 41.1407, -8.6130, &[History, Art]),
    ("Bolh\u{e3}o Market", "Market", "Two floors of what is for dinner", "Restored stone by stone, with the same families behind many of the counters. The smoked fish has a corner of its own.", "Eat standing at the counters along the wall.", MORNING, 0, 60, 41.1496, -8.6071, &[Food, History]),
    ("Cl\u{e9}rigos Tower", "Viewpoint", "Two hundred and some steps", "A baroque bell tower that sailors once steered by. The stairs get narrow near the top, and then there is only sky.", "Go in the last hour. The light is better and the stairs are empty.", DAY, 8, 50, 41.1458, -8.6139, &[History, Adventure]),
    // Lagos
    ("Ponta da Piedade", "Landmark", "Where the coast falls to pieces", "Arches, pillars and caves in yellow rock, with water the colour of glass between them. A stair cut into the cliff goes all the way down.", "Boats go from the foot of the stairs while the sea is calm.", DAYLIGHT, 0, 90, 37.0809, -8.6692, &[Nature, Adventure]),
    ("Lagos Marina", "Market", "Fish that was swimming this morning", "The boats come in, the grills go on, and nobody minds sand on the floor. The fish market across the water is worth the early alarm.", "Ask what came in today and stop reading the menu.", LATE, 0, 75, 37.1095, -8.6735, &[Food, Rest]),
    ("Camilo Beach", "Viewpoint", "Two hundred wooden steps to a cove", "Two small bays with a tunnel between them. In summer it is full by eleven, and at seven in the morning it is yours.", "Look at the tide first. At high water there is little beach left.", DAYLIGHT, 0, 120, 37.0873, -8.6690, &[Rest, Nature]),
    // Kyoto
    ("Fushimi Inari", "Landmark", "Ten thousand gates up a mountain", "Each vermilion gate was given by somebody who hoped for something. Most visitors turn back after the first few hundred, and that is where it gets quiet.", "Keep walking for twenty minutes past the first crossing.", DAYLIGHT, 0, 150, 34.9671, 135.7727, &[History, Nature]),
    ("Nishiki Market", "Market", "Five blocks, one kitchen", "Pickles, knives, tea and things on sticks, in an arcade that has fed the city for four centuries. It is narrow, so nobody hurries.", "Eat in front of the stall you bought from. Walking with food is bad manners here.", DAY, 0, 75, 35.0050, 135.7649, &[Food, History]),
    ("Arashiyama Bamboo", "Viewpoint", "A path with a green ceiling", "The stalks are higher than houses and knock against each other in the wind. The sound is on an official list of things worth hearing.", "Be there before eight, or be there with everybody.", DAYLIGHT, 0, 60, 35.0170, 135.6713, &[Nature, Rest]),
    // Tokyo
    ("Sens\u{14d}-ji", "Landmark", "The oldest temple in a new city", "A thunder gate, a street of rice crackers, and a hall full of incense. People wave the smoke over whatever hurts.", "Come back after dark. The shops are shut and the halls are lit.", DAYLIGHT, 0, 75, 35.7148, 139.7967, &[History, Art]),
    ("Tsukiji Outer Market", "Market", "Breakfast is sushi", "The wholesale halls have moved away and the small streets around them stayed. Knives, dried bonito, and queues that are right.", "Bring cash and arrive hungry before nine.", MORNING, 0, 90, 35.6655, 139.7707, &[Food, Art]),
    ("Tokyo Tower", "Viewpoint", "Orange, and not at all sorry", "Thirteen metres taller than the tower in Paris that it copies. From the deck the city has no edge.", "The park at its foot has the best view of it.", LATE, 12, 75, 35.6586, 139.7454, &[Art, Adventure]),
    // Osaka
    ("Osaka Castle", "Landmark", "A castle that came back twice", "Burned, struck by lightning and rebuilt in concrete, and still the walls below it are made of stones as large as rooms.", "The moat is free, and better than the museum.", DAY, 5, 90, 34.6873, 135.5262, &[History, Art]),
    ("Kuromon Market", "Market", "The city's stomach", "Six hundred metres of tuna, crab and grilled scallops under a glass roof. The word for this in Osaka means to eat until you fall over.", "Start at the far end. The prices fall as you walk.", DAY, 0, 75, 34.6654, 135.5063, &[Food, Rest]),
    ("Umeda Sky Building", "Viewpoint", "Two towers holding hands", "They meet forty floors up, in a ring that is open to the sky. The escalator to it crosses thin air inside a glass tube.", "Go up a quarter of an hour before sunset.", LATE, 11, 60, 34.7053, 135.4903, &[Art, Adventure]),
    // Marrakesh
    ("Bahia Palace", "Landmark", "A hundred and fifty rooms of ceiling", "Cedar, painted and carved, over courtyards of white marble. It was built to be the finest palace of its time, and nobody argued.", "Look up. Everybody photographs the floor.", DAY, 7, 75, 31.6218, -7.9822, &[History, Art]),
    ("Jemaa el-Fnaa", "Market", "A square that turns into a kitchen", "By day it is orange juice and shade. At dusk the carts roll in, the smoke goes up, and a hundred cooks start calling.", "Watch it from a roof first, then go down and eat.", LATE, 0, 90, 31.6258, -7.9891, &[Food, Adventure]),
    ("Majorelle Garden", "Viewpoint", "A blue nobody else has", "A painter planted it for forty years and gave its walls a colour that has his name now. Bamboo, cactus and water, and the street is gone.", "Book the first hour of the day.", DAY, 15, 60, 31.6417, -8.0033, &[Nature, Art]),
    // Chaouen
    ("The Kasbah", "Landmark", "Red walls in a blue town", "The fort is older than the paint. Inside are a garden, a tower, and the quietest bench on the square.", "Climb the tower for the only view over the whole old town.", DAY, 6, 45, 35.1686, -5.2625, &[History, Rest]),
    ("Outa el Hammam", "Market", "Mint tea with a mountain behind it", "The square under the kasbah, with one long row of caf\u{e9}s. Order one tea and keep the table all afternoon.", "Tagine takes an hour if it is any good. Order before you are hungry.", LATE, 0, 75, 35.1683, -5.2630, &[Food, Rest]),
    ("Spanish Mosque", "Viewpoint", "The town turns gold, then blue", "Half an hour up a gravel path to a small white mosque that was never used much. Everybody sits on the wall and says nothing.", "Take a light for the way down.", DAYLIGHT, 0, 90, 35.1664, -5.2553, &[Nature, Adventure]),
    // Cusco
    ("Sacsayhuam\u{e1}n", "Landmark", "Stones the size of buses", "Fitted without mortar, so close that a card will not go between them. Nobody has quite explained how.", "It is above the city, and so are you: walk slowly on the first day.", DAY, 20, 120, -13.5098, -71.9817, &[History, Adventure]),
    ("San Pedro Market", "Market", "Forty kinds of potato", "Juice women on one side, soup on the other, and bread as large as a wheel. The roof is by the workshop of Monsieur Eiffel.", "Point at what your neighbour is having.", MORNING, 0, 60, -13.5214, -71.9835, &[Food, History]),
    ("Qorikancha", "Viewpoint", "A temple of the sun with a church on top", "Its walls were once covered in gold. The Spanish took the gold and built on the walls, and each time the ground shakes it is the church that needs mending.", "The garden below has the best view of both.", DAY, 5, 75, -13.5203, -71.9754, &[History, Art]),
    // Lima
    ("Plaza Mayor", "Landmark", "Where the city was drawn with a ruler", "The cathedral, the palace, and balconies of carved cedar that let you see and not be seen. The city began here in 1535.", "The guard changes at noon, with a brass band.", DAYLIGHT, 0, 75, -12.0464, -77.0297, &[History, Art]),
    ("Surquillo Market", "Market", "Where the chefs shop", "Fruit from the coast, the mountains and the jungle on one table. The ceviche counter in the middle has nine stools.", "Ceviche is for lunch. Nobody here eats it at night.", MORNING, 0, 75, -12.1172, -77.0247, &[Food, Adventure]),
    ("Miraflores Cliffs", "Viewpoint", "A city that ends in the air", "Six miles of park along the edge of a cliff, with the Pacific far below. Paragliders come past at the height of your eyes.", "Rent a bicycle and follow the edge south.", DAYLIGHT, 0, 90, -12.1265, -77.0360, &[Nature, Rest]),
    // Amalfi
    ("Amalfi Cathedral", "Landmark", "Sixty-two steps and a door from Constantinople", "Striped like a zebra and glittering at the top. The cloister beside it is white, cool and almost empty.", "The cloister is the reason to go in.", DAY, 4, 60, 40.6343, 14.6031, &[History, Art]),
    ("Lemon Terraces", "Market", "Lemons as long as a hand", "They grow on walls that people built by hand, under nets, over the sea. You can eat them like apples, with salt.", "Buy from the gardens on the path and not from the shops.", MORNING, 0, 75, 40.6385, 14.6020, &[Food, Nature]),
    ("Villa Rufolo", "Viewpoint", "The terrace that has music", "Umbrella pines, two small domes, and the coast going on for ever. In summer an orchestra plays on a stage that hangs over the drop.", "Take the bus up to Ravello and walk back down to the sea.", DAY, 8, 90, 40.6488, 14.6117, &[Nature, Rest]),
    // Florence
    ("Florence Cathedral", "Landmark", "A dome nobody knew how to build", "It stood open for a century until a goldsmith said that he could close it, and would not say how. Four million bricks, and it still holds.", "Book the climb for the first hour. There is no lift.", DAY, 30, 150, 43.7731, 11.2560, &[Art, History]),
    ("Central Market", "Market", "Iron, glass and tripe", "Butchers and cheese below, kitchens above. The sandwich that the city is proud of is better than it sounds.", "Upstairs is open late. Downstairs shuts at two.", LATE, 0, 60, 43.7765, 11.2533, &[Food, Rest]),
    ("Ponte Vecchio", "Viewpoint", "A bridge with a street on it", "Butchers had it first, and goldsmiths have had it since 1593. From the bridge upstream it looks as if it was drawn by a child who loved windows.", "Stand on the next bridge, Santa Trinita, for the picture.", DAYLIGHT, 0, 40, 43.7680, 11.2531, &[Art, History]),
    // Hanoi
    ("Temple of Literature", "Landmark", "The first university, still quiet", "Five courtyards, one behind the other, and stone turtles with the names of those who passed. Students still come before exams.", "The last courtyard is where people stop hurrying.", DAY, 2, 60, 21.0294, 105.8355, &[History, Art]),
    ("Old Quarter Kitchens", "Market", "Thirty-six streets, one soup", "Every street once sold one thing and has its name. Now they all sell breakfast, on blue plastic stools, from five in the morning.", "Find the pot with the longest queue and sit down.", LATE, 0, 75, 21.0345, 105.8500, &[Food, History]),
    ("Ho\u{e0}n Ki\u{1ebf}m Lake", "Viewpoint", "A tower on a turtle's back", "A king gave his sword back to a turtle here. At six in the morning the whole city stretches, dances and walks around the water.", "At weekends the streets around it have no cars.", DAYLIGHT, 0, 45, 21.0288, 105.8525, &[Rest, Nature]),
    // Hoi An
    ("Japanese Bridge", "Landmark", "A bridge with a roof and two monkeys", "Merchants from Japan built it four hundred years ago to reach merchants from China. There is a small temple in the middle.", "Early, before the lanterns and the crowds.", DAY, 5, 30, 15.8771, 108.3260, &[History, Art]),
    ("Hoi An Market", "Market", "Noodles that exist only here", "The dough for cao l\u{1ea7}u is made with water from one old well, or so everybody says. Herbs, river fish, and tailors on the floor above.", "Go at seven for the fish and stay for breakfast.", MORNING, 0, 75, 15.8770, 108.3313, &[Food, Rest]),
    ("An Bang Beach", "Viewpoint", "Twenty minutes by bicycle, through rice", "Flat sand, round boats made of bamboo, and islands on the horizon. You borrow a chair by ordering a coconut.", "Ride back at five, when the fields turn green again.", DAYLIGHT, 0, 180, 15.9135, 108.3410, &[Rest, Nature]),
    // Athens
    ("Parthenon", "Landmark", "Not one straight line in it", "The columns lean and the floor swells, so that it looks straight to the eye. It has been a temple, a church, a mosque and a powder store.", "Buy the ticket the day before and enter from the south.", DAY, 20, 150, 37.9715, 23.7267, &[History, Art]),
    ("Monastiraki", "Market", "Everything, on one small square", "An underground river, an old mosque, a flea market and the smell of souvlaki. The best things are on the tables without a sign.", "Sunday is the day of the flea market.", LATE, 0, 75, 37.9763, 23.7257, &[Food, Adventure]),
    ("Mount Lycabettus", "Viewpoint", "The other hill", "Higher than the Acropolis, which is why you can look down on it. A white chapel, a bell, and the sea on a clear day.", "Walk up through the pines and take the cable railway down.", DAYLIGHT, 0, 90, 37.9819, 23.7431, &[Nature, Adventure]),
    // Santorini
    ("Oia", "Landmark", "White, blue, and at an edge", "Houses dug into the cliff, one on the roof of the other. The crowd comes for the sunset. The morning is better, and it is empty.", "Be there at seven. Even the cats are friendly then.", DAYLIGHT, 0, 120, 36.4618, 25.3753, &[Art, Rest]),
    ("Ammoudi Bay", "Market", "Octopus drying on a line", "Three hundred steps below the village are four tavernas and the clearest water on the island. The tables stand where the boats tie up.", "Walk down, swim around the corner, eat, and take a taxi up.", LATE, 0, 120, 36.4600, 25.3713, &[Food, Rest]),
    ("Skaros Rock", "Viewpoint", "What is left of a castle town", "Two hundred houses stood on this rock until the earth shook. Now there is a path, a chapel on the far side, and the whole volcano.", "There is no shade at all. Go early or go late.", DAYLIGHT, 0, 90, 36.4326, 25.4181, &[Adventure, History]),
    // Pokhara
    ("Phewa Lake", "Landmark", "A mountain upside down", "On a still morning the white peak of Machapuchare hangs in the water. Nobody is allowed to climb the real one.", "Rent a wooden boat with somebody to row it.", DAYLIGHT, 5, 90, 28.2130, 83.9530, &[Nature, Rest]),
    ("Lakeside Kitchens", "Market", "Momos and mountain talk", "Everybody here is about to walk somewhere or has just come back. The dumplings are the same size and the stories grow.", "Order dal bhat. It is refilled until you say stop.", LATE, 0, 60, 28.2090, 83.9575, &[Food, Rest]),
    ("Sarangkot", "Viewpoint", "Sunrise, one peak at a time", "First the tips go pink, then gold, and then the whole wall of the Annapurnas is there. It takes about four minutes.", "Leave at half past four and bring everything warm you own.", DAYLIGHT, 1, 150, 28.2439, 83.9486, &[Nature, Adventure]),
    // Kathmandu
    ("Boudhanath", "Landmark", "Eyes in all four directions", "One of the largest stupas there is. People walk around it, always with the clock, turning the wheels as they pass.", "Walk with them once before you take a picture.", DAYLIGHT, 4, 75, 27.7215, 85.3620, &[History, Rest]),
    ("Asan Bazaar", "Market", "Six streets meet and argue", "Spice, brass, marigolds and motorcycles, in a square that has been a crossroads since the road to Tibet. There is a temple in the middle of the traffic.", "Follow the smell of roasted lentils.", DAY, 0, 60, 27.7074, 85.3123, &[Food, Adventure]),
    ("Swayambhunath", "Viewpoint", "Three hundred steps, all with monkeys", "The hill was an island when the valley was a lake, they say. From the top you see the whole valley that came after.", "Hide your food. They have seen every trick.", DAYLIGHT, 2, 90, 27.7149, 85.2904, &[History, Art]),
    // Oaxaca
    ("The Observatory", "Landmark", "The one building that stands askew", "Everything on Monte Alb\u{e1}n is square to everything else but this, an arrowhead of stone. It points at a star, and nobody is sure at which.", "Its walls are carved with the towns the city had taken.", DAY, 5, 60, 17.0432, -96.7680, &[History, Art]),
    ("20 de Noviembre", "Market", "A corridor of smoke", "Choose your meat at one stall, your onions at the next, and sit where there is room. Seven kinds of mole, and one of them takes three days.", "Order chocolate with water, the old way.", LATE, 0, 75, 17.0594, -96.7266, &[Food, Art]),
    ("Monte Alb\u{e1}n", "Viewpoint", "They took the top off a mountain", "The Zapotecs made it flat and built a capital on it, a thousand years before the Aztecs. From the south platform you see all three valleys.", "The first bus leaves at half past eight. Be on it.", DAY, 5, 180, 17.0436, -96.7677, &[History, Adventure]),
    // Tulum
    ("Tulum Ruins", "Landmark", "The only Maya city with a beach", "Its castle was a lighthouse too: two windows, and where both lights showed was the gap in the reef. Iguanas have the rest.", "Come at eight, with your swimming things.", DAY, 5, 90, 20.2149, -87.4290, &[History, Nature]),
    ("Taco Stands", "Market", "Pastor, off the spit", "Pork, pineapple and a man with a very long knife. Three of them are lunch, and you will order five.", "The good ones open at six in the evening, on the town side.", LATE, 0, 60, 20.2114, -87.4654, &[Food, Rest]),
    ("Gran Cenote", "Viewpoint", "A window into the ground", "The roof of a cave fell in and left a pool so clear that it looks empty. There are turtles, and bats that sleep all day.", "Shower first and leave the sun cream off. The turtles live here.", DAY, 25, 120, 20.2466, -87.4640, &[Nature, Adventure]),
    // Queenstown
    ("Lake Wakatipu", "Landmark", "A lake that breathes", "Its water rises and falls by a hand every half hour. A steamship from 1912 still crosses it, with coal and a piano.", "Ask to see the engine room. They let you.", DAYLIGHT, 0, 90, -45.0420, 168.6550, &[Nature, Rest]),
    ("Arrowtown", "Market", "Gold in the river, gold in the trees", "A street of miners' cottages with bakeries in them now. In April the whole hillside turns yellow at once.", "You can borrow a pan and still find a flake or two.", DAY, 0, 120, -44.9386, 168.8350, &[Food, History]),
    ("The Remarkables", "Viewpoint", "Named by somebody who was tired", "A wall of grey teeth that goes red in the last light. The road up has no fence and a view at every turn.", "In winter, chains. In summer, a jacket all the same.", DAYLIGHT, 0, 180, -45.0540, 168.8150, &[Adventure, Nature]),
    // Wellington
    ("Te Papa", "Landmark", "A museum that shakes on purpose", "Its name means a box of treasures. There is a house that rides an earthquake, a squid as long as a bus, and a meeting ground you may enter.", "It is large. Choose two floors and be content.", DAY, 0, 150, -41.2905, 174.7821, &[Art, History]),
    ("Cuba Street", "Market", "Coffee is a serious matter", "More caf\u{e9}s for each person than New York, and they all roast. A fountain of buckets has been splashing people since 1969.", "Ask for a flat white, and say nothing about who invented it.", LATE, 0, 75, -41.2938, 174.7755, &[Food, Art]),
    ("Cable Car", "Viewpoint", "Five minutes, straight up", "A red carriage climbs from between the banks to the top of the botanic gardens. Tree ferns, the harbour, and planes landing below you.", "Ride up and walk down through the roses.", DAY, 6, 75, -41.2855, 174.7676, &[Nature, Rest]),
    // Reykjavik
    ("Hallgr\u{ed}mskirkja", "Landmark", "A church like cooling lava", "Its front is the basalt of the coast, in concrete. It took forty years, and you can see it from everywhere in town.", "The tower closes half an hour before the church.", DAY, 9, 60, 64.1417, -21.9266, &[Art, History]),
    ("Old Harbour", "Market", "Soup, fog and whales", "Green tin sheds with lobster soup in them. Boats go out for whales in the day and for the northern lights at night.", "Eat first. The sea is not always kind.", LATE, 0, 75, 64.1523, -21.9440, &[Food, Nature]),
    ("Harpa", "Viewpoint", "Glass that copies the sky", "A concert hall with a skin of glass scales. On a grey day it is steel, and at midnight in June it is pink.", "The building is open to all. Go in and look out.", DAY, 0, 45, 64.1503, -21.9326, &[Art, Rest]),
    // Petra
    ("The Treasury", "Landmark", "The end of a very long crack", "You walk for a mile between walls that nearly touch, and then there is a strip of rose-coloured light with columns in it. It was a tomb, not a treasury.", "Be at the gate when it opens. An hour later it is a town.", DAY, 70, 180, 30.3221, 35.4516, &[History, Art]),
    ("Wadi Musa Kitchens", "Market", "Lamb, rice and dried yoghurt", "The dish is called mansaf, it is eaten with one hand, and it is never made for one person. Somebody will bring you tea first.", "If you are asked to sit, sit.", LATE, 0, 75, 30.3216, 35.4790, &[Food, Rest]),
    ("The Theatre", "Viewpoint", "Four thousand seats out of one rock", "Row upon row was cut into the side of the valley, straight through older tombs. From the top row you see the whole street that the city lived on.", "Climb the far side for the view, in the afternoon.", DAY, 0, 75, 30.3196, 35.4474, &[Adventure, History]),
];

/// Every sight, with an id that stays the same, because journeys and lists point at it.
#[must_use]
pub fn attractions(cities: &[City]) -> Vec<Attraction> {
    let of_city = |index: usize| cities.get(index / 3).map_or(0, |city| city.id);
    let mut out: Vec<Attraction> = (ROWS.iter().enumerate())
        .map(|(index, (name, kind, tagline, summary, tip, hours, price, minutes, latitude, longitude, interests))| Attraction {
            id: index as u32 + 1,
            city: of_city(index),
            name: (*name).into(),
            kind: (*kind).into(),
            tagline: (*tagline).into(),
            summary: (*summary).into(),
            hours: (*hours).into(),
            price: *price,
            minutes: *minutes,
            tip: (*tip).into(),
            place: (*latitude, *longitude),
            at: (0.5, 0.5),
            interests: interests.to_vec(),
        })
        .collect();
    for sights in out.chunks_mut(3) {
        let places: Vec<(f64, f64)> = sights.iter().map(|sight| sight.place).collect();
        for (sight, at) in sights.iter_mut().zip(plotted(&places)) {
            sight.at = at;
        }
    }
    out
}

/// Where `places` stand on a drawn plan, from its top left corner to `(1, 1)`: true to each other, with a margin for the pins.
/// North is up, and a degree of longitude is as much shorter as it is there.
#[must_use]
pub fn plotted(places: &[(f64, f64)]) -> Vec<(f32, f32)> {
    const MARGIN: f64 = 0.16;
    let shrink = places.first().map_or(1.0, |(latitude, _)| latitude.to_radians().cos());
    let flat: Vec<(f64, f64)> = places.iter().map(|(latitude, longitude)| (longitude * shrink, -latitude)).collect();
    let ends = |of: fn(&(f64, f64)) -> f64| {
        flat.iter().map(of).fold((f64::MAX, f64::MIN), |(low, high), value| (low.min(value), high.max(value)))
    };
    let ((west, east), (north, south)) = (ends(|p| p.0), ends(|p| p.1));
    // One scale for both directions, or distances would lie.
    let extent = (east - west).max(south - north).max(1e-9);
    let along = |value: f64, low: f64, high: f64| (0.5 + (value - f64::midpoint(low, high)) / extent * (1.0 - 2.0 * MARGIN)) as f32;
    flat.iter().map(|(x, y)| (along(*x, west, east), along(*y, north, south))).collect()
}

/// The middle of `places`, and how many metres a map has to show for all of them to be on it.
#[must_use]
pub fn region(places: &[(f64, f64)]) -> ((f64, f64), f64) {
    let ends = |of: fn(&(f64, f64)) -> f64| {
        places.iter().map(of).fold((f64::MAX, f64::MIN), |(low, high), value| (low.min(value), high.max(value)))
    };
    let ((south, north), (west, east)) = (ends(|p| p.0), ends(|p| p.1));
    let middle = (f64::midpoint(south, north), f64::midpoint(west, east));
    const DEGREE: f64 = 111_320.0;
    let (high, wide) = ((north - south) * DEGREE, (east - west) * DEGREE * middle.0.to_radians().cos());
    (middle, (high.max(wide) * 1.5).max(1_200.0))
}

/// How far it is from one place to another, in kilometres, as the crow flies.
#[must_use]
pub fn way(from: (f64, f64), to: (f64, f64)) -> f32 {
    let (north, east) = ((to.0 - from.0).to_radians(), (to.1 - from.1).to_radians());
    let half = (north / 2.0).sin().powi(2) + from.0.to_radians().cos() * to.0.to_radians().cos() * (east / 2.0).sin().powi(2);
    (2.0 * 6_371.0 * half.sqrt().asin()) as f32
}

/// How many minutes a way of `km` takes on foot, rounded up to five. Streets are about a third longer than the crow flies. `None`
/// for what nobody walks between two sights.
#[must_use]
pub fn on_foot(km: f32) -> Option<u32> {
    let minutes = km * 1.3 / 4.8 * 60.0;
    (minutes <= 75.0).then(|| ((minutes / 5.0).ceil() as u32).max(1) * 5)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::{Day, generate};

    #[test]
    fn a_way_is_as_long_as_it_is_on_a_map() {
        let km = way((38.7139, -9.1394), (41.1496, -8.6110));
        assert!((km - 274.0).abs() < 3.0, "Lisbon to Porto is 274 km, and not {km}");
        assert_eq!(on_foot(km), None);
        assert_eq!((on_foot(0.0), on_foot(1.0), on_foot(4.0)), (Some(5), Some(20), Some(65)));
        assert!(way((10.0, 20.0), (10.0, 20.0)).abs() < 1e-6);
    }

    #[test]
    fn every_sight_has_its_own_words_and_a_place_near_its_city() {
        let atlas = generate(Day::new(2026, 12, 12));
        let mut said = std::collections::HashSet::new();
        for sight in &atlas.attractions {
            for words in [&sight.name, &sight.tagline, &sight.summary, &sight.tip] {
                assert!(!words.is_empty() && said.insert(words.clone()), "{}: {words:?} stands twice", sight.name);
            }
            assert!(sight.minutes > 0 && !sight.interests.is_empty(), "{}", sight.name);
        }
        for sights in atlas.attractions.chunks(3) {
            assert!(sights.iter().all(|sight| sight.city == sights[0].city));
            let places: Vec<_> = sights.iter().map(|sight| sight.place).collect();
            let (_, metres) = region(&places);
            assert!(metres < 45_000.0, "{}: {metres:.0} m is no city", sights[0].name);
        }
    }

    #[test]
    fn a_plan_is_true_to_the_ground() {
        // One place north of the first, and one as far east of it, on the equator.
        let at = plotted(&[(0.0, 10.0), (0.01, 10.0), (0.0, 10.01)]);
        assert!(at[1].1 < at[0].1 && (at[1].0 - at[0].0).abs() < 1e-3, "north is up: {at:?}");
        assert!(at[2].0 > at[0].0 && (at[2].1 - at[0].1).abs() < 1e-3, "east is right: {at:?}");
        assert!(((at[0].1 - at[1].1) - (at[2].0 - at[0].0)).abs() < 1e-3, "and both are as far: {at:?}");
        assert_eq!(plotted(&[(1.0, 2.0)]), [(0.5, 0.5)], "one alone stands in the middle");
    }

    #[test]
    fn a_map_shows_all_of_them() {
        let ((latitude, longitude), metres) = region(&[(0.0, 10.0), (0.1, 10.0)]);
        assert!((latitude - 0.05).abs() < 1e-9 && (longitude - 10.0).abs() < 1e-9);
        assert!(metres > 11_132.0, "{metres}");
        assert!(region(&[(38.0, -9.0)]).1 >= 1_200.0, "one alone is not a map of a doorstep");
    }
}
