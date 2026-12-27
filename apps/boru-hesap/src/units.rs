//! 12-category bidirectional unit converter (8 everyday + 4 engineering categories).

#[derive(Clone, Copy, Debug)]
pub struct UnitDef {
    pub name: &'static str,
    pub symbol: &'static str,
    /// Factor relative to category base unit (ignored for affine Temperature).
    pub to_base: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct UnitCategory {
    pub id: &'static str,
    pub title: &'static str,
    pub units: &'static [UnitDef],
}

pub const CATEGORIES: &[UnitCategory] = &[
    UnitCategory {
        id: "length",
        title: "Uzunluk",
        units: &[
            UnitDef { name: "Milimetre", symbol: "mm", to_base: 0.001 },
            UnitDef { name: "Santimetre", symbol: "cm", to_base: 0.01 },
            UnitDef { name: "Metre", symbol: "m", to_base: 1.0 },
            UnitDef { name: "Kilometre", symbol: "km", to_base: 1000.0 },
            UnitDef { name: "İnç", symbol: "in", to_base: 0.0254 },
            UnitDef { name: "Fit", symbol: "ft", to_base: 0.3048 },
            UnitDef { name: "Yarda", symbol: "yd", to_base: 0.9144 },
            UnitDef { name: "Mil", symbol: "mi", to_base: 1609.344 },
        ],
    },
    UnitCategory {
        id: "mass",
        title: "Ağırlık",
        units: &[
            UnitDef { name: "Miligram", symbol: "mg", to_base: 1e-6 },
            UnitDef { name: "Gram", symbol: "g", to_base: 0.001 },
            UnitDef { name: "Kilogram", symbol: "kg", to_base: 1.0 },
            UnitDef { name: "Ton", symbol: "t", to_base: 1000.0 },
            UnitDef { name: "Ons", symbol: "oz", to_base: 0.028_349_523_125 },
            UnitDef { name: "Libre", symbol: "lb", to_base: 0.453_592_37 },
        ],
    },
    UnitCategory {
        id: "temp",
        title: "Sıcaklık",
        units: &[
            UnitDef { name: "Celsius", symbol: "°C", to_base: 1.0 },
            UnitDef { name: "Fahrenheit", symbol: "°F", to_base: 1.0 },
            UnitDef { name: "Kelvin", symbol: "K", to_base: 1.0 },
        ],
    },
    UnitCategory {
        id: "data",
        title: "Veri",
        units: &[
            UnitDef { name: "Bit", symbol: "b", to_base: 0.125 },
            UnitDef { name: "Bayt", symbol: "B", to_base: 1.0 },
            UnitDef { name: "Kilobayt (SI)", symbol: "KB", to_base: 1000.0 },
            UnitDef { name: "Megabayt (SI)", symbol: "MB", to_base: 1e6 },
            UnitDef { name: "Gigabayt (SI)", symbol: "GB", to_base: 1e9 },
            UnitDef { name: "Terabayt (SI)", symbol: "TB", to_base: 1e12 },
            UnitDef { name: "Kibibayt", symbol: "KiB", to_base: 1024.0 },
            UnitDef { name: "Mebibayt", symbol: "MiB", to_base: 1024.0 * 1024.0 },
            UnitDef { name: "Gibibayt", symbol: "GiB", to_base: 1024.0 * 1024.0 * 1024.0 },
            UnitDef { name: "Tebibayt", symbol: "TiB", to_base: 1_099_511_627_776.0 },
        ],
    },
    UnitCategory {
        id: "area",
        title: "Alan",
        units: &[
            UnitDef { name: "Santimetrekare", symbol: "cm²", to_base: 1e-4 },
            UnitDef { name: "Metrekare", symbol: "m²", to_base: 1.0 },
            UnitDef { name: "Hektar", symbol: "ha", to_base: 10_000.0 },
            UnitDef { name: "Kilometrekare", symbol: "km²", to_base: 1e6 },
            UnitDef { name: "Dönüm", symbol: "dön", to_base: 1000.0 },
            UnitDef { name: "Akre", symbol: "ac", to_base: 4_046.856_422_4 },
        ],
    },
    UnitCategory {
        id: "volume",
        title: "Hacim",
        units: &[
            UnitDef { name: "Mililitre", symbol: "mL", to_base: 0.001 },
            UnitDef { name: "Litre", symbol: "L", to_base: 1.0 },
            UnitDef { name: "Metreküp", symbol: "m³", to_base: 1000.0 },
            UnitDef { name: "ABD Galon", symbol: "gal", to_base: 3.785_411_784 },
            UnitDef { name: "ABD Su Bardağı", symbol: "cup", to_base: 0.236_588_236_5 },
        ],
    },
    UnitCategory {
        id: "speed",
        title: "Hız",
        units: &[
            UnitDef { name: "Metre / sn", symbol: "m/s", to_base: 1.0 },
            UnitDef { name: "Kilometre / saat", symbol: "km/s", to_base: 1.0 / 3.6 },
            UnitDef { name: "Mil / saat", symbol: "mph", to_base: 0.447_04 },
            UnitDef { name: "Knot", symbol: "kn", to_base: 0.514_444_444 },
        ],
    },
    UnitCategory {
        id: "time",
        title: "Zaman",
        units: &[
            UnitDef { name: "Milisaniye", symbol: "ms", to_base: 0.001 },
            UnitDef { name: "Saniye", symbol: "sn", to_base: 1.0 },
            UnitDef { name: "Dakika", symbol: "dk", to_base: 60.0 },
            UnitDef { name: "Saat", symbol: "sa", to_base: 3600.0 },
            UnitDef { name: "Gün", symbol: "gün", to_base: 86_400.0 },
            UnitDef { name: "Hafta", symbol: "hf", to_base: 604_800.0 },
            UnitDef { name: "Yıl (365g)", symbol: "yıl", to_base: 31_536_000.0 },
        ],
    },
    UnitCategory {
        id: "pressure",
        title: "Basınç",
        units: &[
            UnitDef { name: "Pascal", symbol: "Pa", to_base: 1.0 },
            UnitDef { name: "Kilopascal", symbol: "kPa", to_base: 1000.0 },
            UnitDef { name: "Bar", symbol: "bar", to_base: 100_000.0 },
            UnitDef { name: "Atmosfer", symbol: "atm", to_base: 101_325.0 },
            UnitDef { name: "PSI", symbol: "psi", to_base: 6_894.757_293 },
            UnitDef { name: "mmHg", symbol: "mmHg", to_base: 133.322_387 },
        ],
    },
    UnitCategory {
        id: "energy",
        title: "Enerji",
        units: &[
            UnitDef { name: "Joule", symbol: "J", to_base: 1.0 },
            UnitDef { name: "Kilojoule", symbol: "kJ", to_base: 1000.0 },
            UnitDef { name: "Kalori", symbol: "cal", to_base: 4.184 },
            UnitDef { name: "Kilokalori", symbol: "kcal", to_base: 4184.0 },
            UnitDef { name: "Watt-saat", symbol: "Wh", to_base: 3600.0 },
            UnitDef { name: "Kilowatt-saat", symbol: "kWh", to_base: 3.6e6 },
        ],
    },
    UnitCategory {
        id: "power",
        title: "Güç",
        units: &[
            UnitDef { name: "Watt", symbol: "W", to_base: 1.0 },
            UnitDef { name: "Kilowatt", symbol: "kW", to_base: 1000.0 },
            UnitDef { name: "Megawatt", symbol: "MW", to_base: 1e6 },
            UnitDef { name: "Beygir Gücü", symbol: "hp", to_base: 745.699_872 },
        ],
    },
    UnitCategory {
        id: "angle",
        title: "Açı",
        units: &[
            UnitDef { name: "Derece", symbol: "°", to_base: 1.0 },
            UnitDef { name: "Radyan", symbol: "rad", to_base: 180.0 / std::f64::consts::PI },
            UnitDef { name: "Grad", symbol: "grad", to_base: 0.9 },
            UnitDef { name: "Tur", symbol: "tur", to_base: 360.0 },
        ],
    },
];

pub fn convert_unit(cat_idx: usize, from_idx: usize, to_idx: usize, value: f64) -> f64 {
    let Some(cat) = CATEGORIES.get(cat_idx) else {
        return value;
    };
    if cat.id == "temp" {
        let c = match from_idx {
            0 => value,
            1 => (value - 32.0) * 5.0 / 9.0,
            _ => value - 273.15,
        };
        return match to_idx {
            0 => c,
            1 => c * 9.0 / 5.0 + 32.0,
            _ => c + 273.15,
        };
    }
    let Some(from) = cat.units.get(from_idx) else {
        return value;
    };
    let Some(to) = cat.units.get(to_idx) else {
        return value;
    };
    value * from.to_base / to.to_base
}

pub fn convert_all_in_category(cat_idx: usize, from_idx: usize, value: f64) -> Vec<(String, String, f64)> {
    let Some(cat) = CATEGORIES.get(cat_idx) else {
        return Vec::new();
    };
    cat.units
        .iter()
        .enumerate()
        .map(|(i, u)| {
            (
                u.name.to_string(),
                u.symbol.to_string(),
                convert_unit(cat_idx, from_idx, i, value),
            )
        })
        .collect()
}
