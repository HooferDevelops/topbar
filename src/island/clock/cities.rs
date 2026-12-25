//! City names for the world clocks.
use crate::services::calendar::zones;
use chrono_tz::Tz;

#[derive(Clone, Debug, PartialEq)]
pub struct City {
    pub name: String,
    pub region: String,
    pub zone: Tz,
}

/// Cities per zone; larger places first within a country.
#[rustfmt::skip]
const CITIES: &[(&str, &str, &str)] = &[
    ("Europe/London", "United Kingdom", "London,Manchester,Birmingham,Edinburgh,Glasgow,Liverpool,Bristol,Leeds,Cardiff,Belfast,Cambridge,Oxford"),
    ("Europe/Dublin", "Ireland", "Dublin,Cork,Galway"),
    ("Europe/Paris", "France", "Paris,Marseille,Lyon,Toulouse,Nice,Bordeaux,Lille,Nantes,Strasbourg"),
    ("Europe/Berlin", "Germany", "Berlin,Hamburg,Munich,Cologne,Frankfurt,Stuttgart,Düsseldorf,Leipzig,Dresden,Hanover,Nuremberg,Bremen"),
    ("Europe/Madrid", "Spain", "Madrid,Barcelona,Valencia,Seville,Málaga,Bilbao,Palma"),
    ("Atlantic/Canary", "Spain", "Las Palmas,Tenerife"),
    ("Europe/Lisbon", "Portugal", "Lisbon,Porto"),
    ("Europe/Rome", "Italy", "Rome,Milan,Naples,Turin,Florence,Bologna,Venice,Palermo"),
    ("Europe/Amsterdam", "Netherlands", "Amsterdam,Rotterdam,The Hague,Utrecht,Eindhoven"),
    ("Europe/Brussels", "Belgium", "Brussels,Antwerp,Ghent"),
    ("Europe/Luxembourg", "Luxembourg", "Luxembourg"),
    ("Europe/Zurich", "Switzerland", "Zürich,Geneva,Basel,Bern,Lausanne"),
    ("Europe/Vienna", "Austria", "Vienna,Salzburg,Graz,Innsbruck"),
    ("Europe/Copenhagen", "Denmark", "Copenhagen,Aarhus"),
    ("Europe/Stockholm", "Sweden", "Stockholm,Gothenburg,Malmö,Uppsala"),
    ("Europe/Oslo", "Norway", "Oslo,Bergen,Trondheim"),
    ("Europe/Helsinki", "Finland", "Helsinki,Tampere,Turku"),
    ("Atlantic/Reykjavik", "Iceland", "Reykjavík"),
    ("Europe/Warsaw", "Poland", "Warsaw,Kraków,Gdańsk,Wrocław,Poznań,Łódź"),
    ("Europe/Prague", "Czechia", "Prague,Brno"),
    ("Europe/Bratislava", "Slovakia", "Bratislava"),
    ("Europe/Budapest", "Hungary", "Budapest"),
    ("Europe/Bucharest", "Romania", "Bucharest,Cluj-Napoca"),
    ("Europe/Sofia", "Bulgaria", "Sofia"),
    ("Europe/Athens", "Greece", "Athens,Thessaloniki"),
    ("Europe/Belgrade", "Serbia", "Belgrade"),
    ("Europe/Zagreb", "Croatia", "Zagreb,Split,Dubrovnik"),
    ("Europe/Ljubljana", "Slovenia", "Ljubljana"),
    ("Europe/Sarajevo", "Bosnia and Herzegovina", "Sarajevo"),
    ("Europe/Skopje", "North Macedonia", "Skopje"),
    ("Europe/Tirane", "Albania", "Tirana"),
    ("Europe/Kiev", "Ukraine", "Kyiv,Kiev,Lviv,Odesa,Kharkiv"),
    ("Europe/Chisinau", "Moldova", "Chișinău"),
    ("Europe/Minsk", "Belarus", "Minsk"),
    ("Europe/Vilnius", "Lithuania", "Vilnius"),
    ("Europe/Riga", "Latvia", "Riga"),
    ("Europe/Tallinn", "Estonia", "Tallinn"),
    ("Europe/Istanbul", "Türkiye", "Istanbul,Ankara,Izmir,Antalya"),
    ("Europe/Moscow", "Russia", "Moscow,Saint Petersburg,Kazan"),
    ("Asia/Yekaterinburg", "Russia", "Yekaterinburg"),
    ("Asia/Novosibirsk", "Russia", "Novosibirsk"),
    ("Asia/Vladivostok", "Russia", "Vladivostok"),
    ("Europe/Malta", "Malta", "Valletta"),
    ("Asia/Nicosia", "Cyprus", "Nicosia,Limassol"),
    ("Europe/Monaco", "Monaco", "Monaco"),
    ("America/New_York", "United States", "New York,Washington,New York City,Boston,Miami,Atlanta,Philadelphia,Detroit,Orlando,Tampa,Charlotte,Pittsburgh,Cleveland,Columbus,Baltimore,Raleigh,Buffalo,Cincinnati,Jacksonville"),
    ("America/Chicago", "United States", "Chicago,Houston,Dallas,Austin,San Antonio,Minneapolis,New Orleans,Nashville,St. Louis,Kansas City,Milwaukee,Oklahoma City,Memphis,Omaha"),
    ("America/Denver", "United States", "Denver,Salt Lake City,Albuquerque,Boulder,El Paso"),
    ("America/Phoenix", "United States", "Phoenix,Tucson"),
    ("America/Boise", "United States", "Boise"),
    ("America/Los_Angeles", "United States", "Los Angeles,San Francisco,Seattle,San Diego,Las Vegas,Portland,San Jose,Sacramento,Oakland,Palo Alto"),
    ("America/Anchorage", "United States", "Anchorage"),
    ("Pacific/Honolulu", "United States", "Honolulu"),
    ("America/Indianapolis", "United States", "Indianapolis"),
    ("America/Puerto_Rico", "Puerto Rico", "San Juan"),
    ("America/Toronto", "Canada", "Toronto,Montreal,Ottawa,Quebec City"),
    ("America/Vancouver", "Canada", "Vancouver,Victoria"),
    ("America/Edmonton", "Canada", "Calgary,Edmonton"),
    ("America/Winnipeg", "Canada", "Winnipeg"),
    ("America/Regina", "Canada", "Regina,Saskatoon"),
    ("America/Halifax", "Canada", "Halifax"),
    ("America/St_Johns", "Canada", "St. John's"),
    ("America/Mexico_City", "Mexico", "Mexico City,Guadalajara"),
    ("America/Monterrey", "Mexico", "Monterrey"),
    ("America/Tijuana", "Mexico", "Tijuana"),
    ("America/Cancun", "Mexico", "Cancún"),
    ("America/Guatemala", "Guatemala", "Guatemala City"),
    ("America/Costa_Rica", "Costa Rica", "San José"),
    ("America/Panama", "Panama", "Panama City"),
    ("America/El_Salvador", "El Salvador", "San Salvador"),
    ("America/Tegucigalpa", "Honduras", "Tegucigalpa"),
    ("America/Managua", "Nicaragua", "Managua"),
    ("America/Havana", "Cuba", "Havana"),
    ("America/Jamaica", "Jamaica", "Kingston"),
    ("America/Santo_Domingo", "Dominican Republic", "Santo Domingo"),
    ("America/Port_of_Spain", "Trinidad and Tobago", "Port of Spain"),
    ("America/Barbados", "Barbados", "Bridgetown"),
    ("America/Sao_Paulo", "Brazil", "São Paulo,Rio de Janeiro,Brasília,Belo Horizonte,Curitiba,Porto Alegre,Florianópolis"),
    ("America/Bahia", "Brazil", "Salvador"),
    ("America/Fortaleza", "Brazil", "Fortaleza"),
    ("America/Recife", "Brazil", "Recife"),
    ("America/Manaus", "Brazil", "Manaus"),
    ("America/Buenos_Aires", "Argentina", "Buenos Aires,Córdoba,Rosario"),
    ("America/Santiago", "Chile", "Santiago"),
    ("America/Bogota", "Colombia", "Bogotá,Medellín,Cali,Cartagena"),
    ("America/Lima", "Peru", "Lima,Cusco"),
    ("America/Guayaquil", "Ecuador", "Quito,Guayaquil"),
    ("America/Caracas", "Venezuela", "Caracas"),
    ("America/La_Paz", "Bolivia", "La Paz"),
    ("America/Asuncion", "Paraguay", "Asunción"),
    ("America/Montevideo", "Uruguay", "Montevideo"),
    ("Asia/Tokyo", "Japan", "Tokyo,Osaka,Kyoto,Yokohama,Nagoya,Sapporo,Fukuoka,Kobe,Hiroshima"),
    ("Asia/Seoul", "South Korea", "Seoul,Busan,Incheon"),
    ("Asia/Pyongyang", "North Korea", "Pyongyang"),
    ("Asia/Shanghai", "China", "Shanghai,Beijing,Shenzhen,Guangzhou,Chengdu,Hangzhou,Wuhan,Chongqing,Nanjing,Tianjin,Xi'an,Suzhou"),
    ("Asia/Hong_Kong", "Hong Kong", "Hong Kong"),
    ("Asia/Macau", "Macau", "Macau"),
    ("Asia/Taipei", "Taiwan", "Taipei,Kaohsiung"),
    ("Asia/Singapore", "Singapore", "Singapore"),
    ("Asia/Kuala_Lumpur", "Malaysia", "Kuala Lumpur,Penang"),
    ("Asia/Bangkok", "Thailand", "Bangkok,Chiang Mai,Phuket"),
    ("Asia/Ho_Chi_Minh", "Vietnam", "Ho Chi Minh City,Hanoi,Da Nang,Saigon"),
    ("Asia/Phnom_Penh", "Cambodia", "Phnom Penh"),
    ("Asia/Vientiane", "Laos", "Vientiane"),
    ("Asia/Rangoon", "Myanmar", "Yangon"),
    ("Asia/Manila", "Philippines", "Manila,Cebu,Davao"),
    ("Asia/Jakarta", "Indonesia", "Jakarta,Bandung,Surabaya,Yogyakarta"),
    ("Asia/Makassar", "Indonesia", "Bali,Denpasar,Makassar"),
    ("Asia/Kolkata", "India", "Mumbai,Delhi,New Delhi,Bengaluru,Bangalore,Hyderabad,Chennai,Kolkata,Pune,Ahmedabad,Jaipur,Goa,Kochi"),
    ("Asia/Colombo", "Sri Lanka", "Colombo"),
    ("Asia/Kathmandu", "Nepal", "Kathmandu"),
    ("Asia/Thimphu", "Bhutan", "Thimphu"),
    ("Asia/Dhaka", "Bangladesh", "Dhaka,Chittagong"),
    ("Asia/Karachi", "Pakistan", "Karachi,Lahore,Islamabad"),
    ("Asia/Kabul", "Afghanistan", "Kabul"),
    ("Asia/Tashkent", "Uzbekistan", "Tashkent,Samarkand"),
    ("Asia/Almaty", "Kazakhstan", "Almaty,Astana"),
    ("Asia/Bishkek", "Kyrgyzstan", "Bishkek"),
    ("Asia/Ulaanbaatar", "Mongolia", "Ulaanbaatar"),
    ("Asia/Tbilisi", "Georgia", "Tbilisi,Batumi"),
    ("Asia/Yerevan", "Armenia", "Yerevan"),
    ("Asia/Baku", "Azerbaijan", "Baku"),
    ("Asia/Tehran", "Iran", "Tehran"),
    ("Asia/Dubai", "United Arab Emirates", "Dubai,Abu Dhabi,Sharjah"),
    ("Asia/Muscat", "Oman", "Muscat"),
    ("Asia/Riyadh", "Saudi Arabia", "Riyadh,Jeddah,Mecca"),
    ("Asia/Qatar", "Qatar", "Doha"),
    ("Asia/Bahrain", "Bahrain", "Manama"),
    ("Asia/Kuwait", "Kuwait", "Kuwait City"),
    ("Asia/Baghdad", "Iraq", "Baghdad,Erbil"),
    ("Asia/Jerusalem", "Israel", "Jerusalem,Tel Aviv,Haifa"),
    ("Asia/Hebron", "Palestine", "Ramallah,Hebron"),
    ("Asia/Gaza", "Palestine", "Gaza"),
    ("Asia/Beirut", "Lebanon", "Beirut"),
    ("Asia/Amman", "Jordan", "Amman"),
    ("Asia/Damascus", "Syria", "Damascus"),
    ("Australia/Sydney", "Australia", "Sydney,Canberra,Newcastle,Wollongong"),
    ("Australia/Melbourne", "Australia", "Melbourne,Geelong"),
    ("Australia/Brisbane", "Australia", "Brisbane,Gold Coast,Cairns"),
    ("Australia/Perth", "Australia", "Perth"),
    ("Australia/Adelaide", "Australia", "Adelaide"),
    ("Australia/Hobart", "Australia", "Hobart"),
    ("Australia/Darwin", "Australia", "Darwin"),
    ("Pacific/Auckland", "New Zealand", "Auckland,Wellington,Christchurch,Queenstown"),
    ("Pacific/Fiji", "Fiji", "Suva"),
    ("Pacific/Port_Moresby", "Papua New Guinea", "Port Moresby"),
    ("Pacific/Guam", "Guam", "Hagåtña"),
    ("Pacific/Tahiti", "French Polynesia", "Papeete"),
    ("Africa/Cairo", "Egypt", "Cairo,Alexandria,Giza"),
    ("Africa/Casablanca", "Morocco", "Casablanca,Marrakesh,Rabat,Fez"),
    ("Africa/Algiers", "Algeria", "Algiers"),
    ("Africa/Tunis", "Tunisia", "Tunis"),
    ("Africa/Tripoli", "Libya", "Tripoli"),
    ("Africa/Khartoum", "Sudan", "Khartoum"),
    ("Africa/Lagos", "Nigeria", "Lagos,Abuja,Kano"),
    ("Africa/Accra", "Ghana", "Accra,Kumasi"),
    ("Africa/Abidjan", "Ivory Coast", "Abidjan"),
    ("Africa/Dakar", "Senegal", "Dakar"),
    ("Africa/Nairobi", "Kenya", "Nairobi,Mombasa"),
    ("Africa/Addis_Ababa", "Ethiopia", "Addis Ababa"),
    ("Africa/Kampala", "Uganda", "Kampala"),
    ("Africa/Dar_es_Salaam", "Tanzania", "Dar es Salaam,Zanzibar,Dodoma"),
    ("Africa/Kigali", "Rwanda", "Kigali"),
    ("Africa/Kinshasa", "DR Congo", "Kinshasa"),
    ("Africa/Luanda", "Angola", "Luanda"),
    ("Africa/Lusaka", "Zambia", "Lusaka"),
    ("Africa/Harare", "Zimbabwe", "Harare"),
    ("Africa/Maputo", "Mozambique", "Maputo"),
    ("Africa/Windhoek", "Namibia", "Windhoek"),
    ("Africa/Gaborone", "Botswana", "Gaborone"),
    ("Africa/Johannesburg", "South Africa", "Johannesburg,Cape Town,Durban,Pretoria"),
    ("Indian/Mauritius", "Mauritius", "Port Louis"),
    ("Indian/Antananarivo", "Madagascar", "Antananarivo"),
    ("Indian/Maldives", "Maldives", "Malé"),
    ("America/New_York", "ET, EST, EDT", "Eastern Time"),
    ("America/Chicago", "CT, CST, CDT", "Central Time"),
    ("America/Denver", "MT, MST, MDT", "Mountain Time"),
    ("America/Los_Angeles", "PT, PST, PDT", "Pacific Time"),
    ("Europe/Paris", "CET, CEST", "Central European Time"),
    ("Asia/Kolkata", "IST", "India Time"),
    ("Asia/Tokyo", "JST", "Japan Time"),
    ("UTC", "Coordinated Universal Time", "UTC"),
];

/// Lower case without accents.
fn fold(s: &str) -> String {
    s.chars()
        .flat_map(char::to_lowercase)
        .filter_map(|c| {
            Some(match c {
                'á' | 'à' | 'â' | 'ã' | 'ä' | 'å' | 'ā' => 'a',
                'é' | 'è' | 'ê' | 'ë' | 'ē' => 'e',
                'í' | 'ì' | 'î' | 'ï' | 'ı' => 'i',
                'ó' | 'ò' | 'ô' | 'õ' | 'ö' | 'ø' => 'o',
                'ú' | 'ù' | 'û' | 'ü' => 'u',
                'ñ' | 'ń' => 'n',
                'ç' | 'ć' => 'c',
                'ł' => 'l',
                'ș' | 'ş' | 'ś' => 's',
                'ź' | 'ż' => 'z',
                'ă' => 'a',
                '_' | '-' | ',' => ' ',
                '.' | '\'' | '\u{2019}' | '\u{307}' => return None,
                c => c,
            })
        })
        .collect()
}

/// Name a zone is shown by when nothing better is known: "America/New_York" -> "New York".
pub fn zone_city(z: Tz) -> String {
    let n = z.name();
    if n.starts_with("Etc/") { n[4..].into() } else { n.rsplit('/').next().unwrap_or(n).replace('_', " ") }
}

/// Best matches for what was typed, at most `max`.
pub fn search(q: &str, max: usize) -> Vec<City> {
    let q = fold(q.trim());
    if q.is_empty() {
        return vec![];
    }
    let words = |s: &str| s.split(' ').any(|w| w.starts_with(&q)) || (q.contains(' ') && s.contains(&format!(" {q}")));
    let mut hits: Vec<(usize, usize, City)> = vec![];
    let mut n = 0;
    for (zone, region, names) in CITIES {
        let r = fold(region);
        let Some(tz) = zones::find(zone) else { continue };
        // Named after a zone, not a place: "Pacific Time".
        let abbr = !region.contains(char::is_lowercase);
        for (i, name) in names.split(',').enumerate() {
            n += 1;
            let c = fold(name);
            let rank = if c == q || r == q {
                0
            } else if c.starts_with(&q) {
                if abbr { 5 } else { 1 }
            } else if q.len() <= 4 && r.split(' ').any(|w| w == q) {
                2
            } else if words(&c) {
                3
            } else if r.starts_with(&q) {
                4 + (i > 4) as usize
            } else if words(&r) {
                6
            } else if q.len() > 2 && c.contains(&q) {
                7
            } else {
                continue;
            };
            hits.push((rank, n, City { name: name.to_string(), region: region.to_string(), zone: tz }));
        }
    }
    for tz in chrono_tz::TZ_VARIANTS {
        n += 1;
        let (name, full) = (zone_city(tz), fold(tz.name()));
        let c = fold(&name);
        let old = tz.name().starts_with("Etc/") || !tz.name().contains('/') || ["US/", "Canada/", "Brazil/", "Mexico/", "Chile/"].iter().any(|p| tz.name().starts_with(p));
        let rank = if c == q {
            1
        } else if c.starts_with(&q) {
            3
        } else if words(&c) {
            5
        } else if full.contains(&q) {
            8
        } else {
            continue;
        };
        hits.push((rank + old as usize * 6, n, City { name, region: tz.name().replace('_', " "), zone: tz }));
    }
    hits.sort_by_key(|h| (h.0, h.1));
    let mut out: Vec<City> = vec![];
    for (_, _, c) in hits {
        if !out.iter().any(|o| fold(&o.name) == fold(&c.name) && (o.zone == c.zone || c.region.contains('/') || !c.region.contains(' ') && c.region == c.name)) {
            out.push(c);
            if out.len() == max {
                break;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn top(q: &str) -> String {
        search(q, 6).first().map_or("-".into(), |c| format!("{} {}", c.name, c.zone.name()))
    }
    #[test]
    fn every_city_has_a_zone() {
        for (z, _, _) in CITIES {
            assert!(zones::find(z).is_some(), "{z}");
        }
    }
    #[test]
    fn finds() {
        for (q, want) in [
            ("lon", "London Europe/London"),
            ("sao paulo", "São Paulo America/Sao_Paulo"),
            ("zurich", "Zürich Europe/Zurich"),
            ("krakow", "Kraków Europe/Warsaw"),
            ("york", "New York America/New_York"),
            ("new y", "New York America/New_York"),
            ("st johns", "St. John's America/St_Johns"),
            ("japan", "Tokyo Asia/Tokyo"),
            ("india", "Mumbai Asia/Kolkata"),
            ("sao", "São Paulo America/Sao_Paulo"),
            ("pacific t", "Pacific Time America/Los_Angeles"),
            ("pst", "Pacific Time America/Los_Angeles"),
            ("utc", "UTC UTC"),
            ("kerguelen", "Kerguelen Indian/Kerguelen"),
            ("europe/lon", "London Europe/London"),
            ("gmt+5", "GMT+5 Etc/GMT+5"),
            ("zzzz", "-"),
            ("  ", "-"),
        ] {
            assert_eq!(top(q), want, "{q}");
        }
    }
    #[test]
    fn every_zone_can_be_found() {
        for z in chrono_tz::TZ_VARIANTS {
            let q = z.name();
            assert!(search(q, 50).iter().any(|c| c.zone.name() == q || zone_city(z) == c.name), "{q}");
        }
    }
    #[test]
    fn no_doubles() {
        for q in ["l", "san", "a", "port", "new"] {
            let r = search(q, 40);
            for (i, a) in r.iter().enumerate() {
                assert!(!r[..i].iter().any(|b| a.name == b.name && a.zone == b.zone), "{q}: {}", a.name);
            }
        }
    }
}
