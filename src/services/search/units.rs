//! Unit table for the calculator. Factors convert to SI base units (bytes for data, radians for angles).

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Dim {
    Bare,
    Length,
    Area,
    Volume,
    Mass,
    Temp,
    Time,
    Speed,
    Data,
    Angle,
    Energy,
    Pressure,
    Power,
}

#[derive(Debug)]
pub struct Unit {
    pub dim: Dim,
    pub k: f64,
    /// Added before scaling; only temperatures need it.
    pub off: f64,
    pub sym: &'static str,
    /// Lower-case names separated by '|'. A trailing plural "s" is understood.
    names: &'static str,
    /// Unit shown when no target is given.
    pub alt: &'static str,
}

const fn u(dim: Dim, k: f64, sym: &'static str, names: &'static str, alt: &'static str) -> Unit {
    Unit { dim, k, off: 0.0, sym, names, alt }
}

use Dim::*;
const YEAR: f64 = 365.2425 * 86400.0;
pub static UNITS: &[Unit] = &[
    u(Length, 1.0, "m", "m|metre|meter", "ft"),
    u(Length, 1e3, "km", "km|kilometre|kilometer|kms", "mi"),
    u(Length, 0.01, "cm", "cm|centimetre|centimeter", "in"),
    u(Length, 1e-3, "mm", "mm|millimetre|millimeter", "in"),
    u(Length, 1e-6, "µm", "um|µm|μm|micron|micrometre|micrometer", "mm"),
    u(Length, 1e-9, "nm", "nm|nanometre|nanometer", "µm"),
    u(Length, 0.0254, "in", "in|inch|inches|″", "cm"),
    u(Length, 0.3048, "ft", "ft|foot|feet|′", "m"),
    u(Length, 0.9144, "yd", "yd|yard", "m"),
    u(Length, 1609.344, "mi", "mi|mile", "km"),
    u(Length, 1852.0, "nmi", "nmi|nautical mile", "km"),
    u(Length, 9.4607304725808e15, "ly", "ly|light year|lightyear", "km"),
    u(Length, 149_597_870_700.0, "au", "au|astronomical unit", "km"),
    u(Area, 1.0, "m²", "m2|m²|m^2|sqm|sq m|square metre|square meter", "ft²"),
    u(Area, 1e6, "km²", "km2|km²|km^2|sqkm|sq km|square kilometre|square kilometer", "mi²"),
    u(Area, 1e-4, "cm²", "cm2|cm²|cm^2|sq cm|square centimetre|square centimeter", "in²"),
    u(Area, 1e-6, "mm²", "mm2|mm²|mm^2|sq mm|square millimetre|square millimeter", "cm²"),
    u(Area, 0.00064516, "in²", "in2|in²|in^2|sqin|sq in|square inch|square inches", "cm²"),
    u(Area, 0.09290304, "ft²", "ft2|ft²|ft^2|sqft|sq ft|square foot|square feet", "m²"),
    u(Area, 0.83612736, "yd²", "yd2|yd²|yd^2|sq yd|square yard", "m²"),
    u(Area, 2_589_988.110336, "mi²", "mi2|mi²|mi^2|sq mi|square mile", "km²"),
    u(Area, 4046.8564224, "ac", "ac|acre", "ha"),
    u(Area, 1e4, "ha", "ha|hectare", "ac"),
    u(Volume, 1.0, "m³", "m3|m³|m^3|cubic metre|cubic meter|cbm", "ft³"),
    u(Volume, 1e-3, "L", "l|litre|liter|lt", "gal"),
    u(Volume, 1e-6, "mL", "ml|millilitre|milliliter|cc|cm3|cm³|cm^3|cubic centimetre|cubic centimeter", "fl oz"),
    u(Volume, 1e-5, "cL", "cl|centilitre|centiliter", "fl oz"),
    u(Volume, 1e-4, "dL", "dl|decilitre|deciliter", "fl oz"),
    u(Volume, 1.6387064e-5, "in³", "in3|in³|in^3|cu in|cubic inch|cubic inches", "mL"),
    u(Volume, 0.028316846592, "ft³", "ft3|ft³|ft^3|cu ft|cubic foot|cubic feet", "m³"),
    u(Volume, 0.764554857984, "yd³", "yd3|yd³|yd^3|cubic yard", "m³"),
    u(Volume, 0.003785411784, "gal", "gal|gallon", "L"),
    u(Volume, 0.00454609, "imp gal", "imp gal|imperial gallon|uk gallon|uk gal", "L"),
    u(Volume, 0.000946352946, "qt", "qt|quart", "L"),
    u(Volume, 0.000473176473, "pt", "pt|pint", "mL"),
    u(Volume, 0.0002365882365, "cup", "cup", "mL"),
    u(Volume, 2.95735295625e-5, "fl oz", "fl oz|floz|fluid ounce", "mL"),
    u(Volume, 1.478676478125e-5, "tbsp", "tbsp|tablespoon", "mL"),
    u(Volume, 4.92892159375e-6, "tsp", "tsp|teaspoon", "mL"),
    u(Mass, 1.0, "kg", "kg|kilo|kilogram|kilogramme|kgs", "lb"),
    u(Mass, 1e-3, "g", "g|gram|gramme|gr", "oz"),
    u(Mass, 1e-6, "mg", "mg|milligram", "g"),
    u(Mass, 1e-9, "µg", "ug|µg|μg|mcg|microgram", "mg"),
    u(Mass, 1e3, "t", "t|tonne|metric ton", "lb"),
    u(Mass, 0.45359237, "lb", "lb|lbs|pound", "kg"),
    u(Mass, 0.028349523125, "oz", "oz|ounce", "g"),
    u(Mass, 6.35029318, "st", "st|stone", "kg"),
    u(Mass, 907.18474, "ton", "ton|short ton|us ton", "kg"),
    Unit { dim: Temp, k: 1.0, off: 273.15, sym: "°C", names: "c|°c|℃|celsius|celcius|centigrade|deg c|degree c|degrees c|degree celsius|degrees celsius", alt: "°F" },
    Unit { dim: Temp, k: 5.0 / 9.0, off: 459.67, sym: "°F", names: "f|°f|℉|fahrenheit|farenheit|deg f|degree f|degrees f|degree fahrenheit|degrees fahrenheit", alt: "°C" },
    u(Temp, 1.0, "K", "k|kelvin", "°C"),
    u(Time, 1.0, "s", "s|sec|second", "min"),
    u(Time, 1e-3, "ms", "ms|msec|millisecond", "s"),
    u(Time, 1e-6, "µs", "us|µs|μs|microsecond", "ms"),
    u(Time, 1e-9, "ns", "ns|nanosecond", "µs"),
    u(Time, 60.0, "min", "min|minute", "h"),
    u(Time, 3600.0, "h", "h|hr|hour", "min"),
    u(Time, 86400.0, "days", "d|day", "h"),
    u(Time, 604800.0, "weeks", "wk|week", "days"),
    u(Time, YEAR / 12.0, "months", "mo|month", "days"),
    u(Time, YEAR, "years", "y|yr|year", "days"),
    u(Time, YEAR * 10.0, "decades", "decade", "years"),
    u(Time, YEAR * 100.0, "centuries", "century|centuries", "years"),
    u(Speed, 1.0, "m/s", "m/s|mps|metre per second|metres per second|meter per second|meters per second", "km/h"),
    u(Speed, 1.0 / 3.6, "km/h", "km/h|kmh|kph|km/hr|km per hour|kilometre per hour|kilometres per hour|kilometer per hour|kilometers per hour", "mph"),
    u(Speed, 0.44704, "mph", "mph|mi/h|mile per hour|miles per hour", "km/h"),
    u(Speed, 0.3048, "ft/s", "ft/s|fps|foot per second|feet per second", "m/s"),
    u(Speed, 1852.0 / 3600.0, "kn", "kn|kt|kts|knot", "km/h"),
    u(Speed, 340.29, "mach", "mach", "km/h"),
    u(Data, 1.0, "B", "b|byte", "KiB"),
    u(Data, 1e3, "kB", "kb|kilobyte", "MB"),
    u(Data, 1e6, "MB", "mb|megabyte", "GB"),
    u(Data, 1e9, "GB", "gb|gigabyte|gig", "GiB"),
    u(Data, 1e12, "TB", "tb|terabyte", "TiB"),
    u(Data, 1e15, "PB", "pb|petabyte", "TB"),
    u(Data, 1024.0, "KiB", "kib|kibibyte", "kB"),
    u(Data, 1048576.0, "MiB", "mib|mebibyte", "MB"),
    u(Data, 1073741824.0, "GiB", "gib|gibibyte", "GB"),
    u(Data, 1099511627776.0, "TiB", "tib|tebibyte", "TB"),
    u(Data, 0.125, "bit", "bit", "B"),
    u(Data, 125.0, "kbit", "kbit|kilobit", "kB"),
    u(Data, 125e3, "Mbit", "mbit|megabit", "MB"),
    u(Data, 125e6, "Gbit", "gbit|gigabit", "GB"),
    u(Angle, std::f64::consts::PI / 180.0, "°", "°|deg|degree", "rad"),
    u(Angle, 1.0, "rad", "rad|radian", "°"),
    u(Angle, std::f64::consts::TAU, "turns", "turn|revolution", "°"),
    u(Energy, 1.0, "J", "j|joule", "cal"),
    u(Energy, 1e3, "kJ", "kj|kilojoule", "kcal"),
    u(Energy, 4.184, "cal", "cal|calorie", "J"),
    u(Energy, 4184.0, "kcal", "kcal|kilocalorie", "kJ"),
    u(Energy, 3600.0, "Wh", "wh|watt hour", "kJ"),
    u(Energy, 3.6e6, "kWh", "kwh|kilowatt hour", "MJ"),
    u(Energy, 1e6, "MJ", "mj|megajoule", "kWh"),
    u(Pressure, 1.0, "Pa", "pa|pascal", "bar"),
    u(Pressure, 1e3, "kPa", "kpa|kilopascal", "psi"),
    u(Pressure, 1e5, "bar", "bar", "psi"),
    u(Pressure, 100.0, "mbar", "mbar|hpa|millibar|hectopascal", "psi"),
    u(Pressure, 6894.757293168, "psi", "psi", "bar"),
    u(Pressure, 101325.0, "atm", "atm|atmosphere", "bar"),
    u(Power, 1.0, "W", "w|watt", "hp"),
    u(Power, 1e3, "kW", "kw|kilowatt", "hp"),
    u(Power, 1e6, "MW", "megawatt", "kW"),
    u(Power, 745.6998715822702, "hp", "hp|horsepower", "kW"),
];

impl Unit {
    pub fn names(&self) -> impl Iterator<Item = &'static str> {
        self.names.split('|')
    }
    pub fn to_base(&self, v: f64) -> f64 {
        (v + self.off) * self.k
    }
    pub fn of_base(&self, v: f64) -> f64 {
        v / self.k - self.off
    }
}

pub fn by_symbol(sym: &str) -> Option<&'static Unit> {
    UNITS.iter().find(|u| u.sym == sym)
}
/// Looks up a lower-case name.
pub fn find(name: &str) -> Option<&'static Unit> {
    let exact = |n: &str| UNITS.iter().find(|u| u.names().any(|m| m == n));
    exact(name).or_else(|| name.strip_suffix('s').filter(|n| n.chars().count() > 2 || *n == "yr" || *n == "hr" || *n == "wk").and_then(exact))
}
/// Whether some unit name starts with this unfinished word.
pub fn is_prefix(word: &str) -> bool {
    UNITS.iter().any(|u| u.names().any(|m| m.starts_with(word)))
}
