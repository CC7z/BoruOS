//! boru-hesap - BörüHesap: Normal, Bilimsel, Desmos Grafik, SAT Bluebook, Birim & Kur Hesap Makinesi
//! (Native Rust + GTK4, Börü OS v2.0 design system).

mod currency;
mod graph;
mod history;
mod math_engine;
mod units;
mod ui;

use std::env;
use std::fs;
use std::process::ExitCode;

use boru_ui_rs::{build_gtk4_css, ThemeController};
use gtk4::gio;
use gtk4::prelude::*;
use gtk4::Application;

use crate::currency::{
    convert_currency, parse_frankfurter_json, parse_tcmb_xml, set_manual_rate, CurrencyState,
};
use crate::graph::{
    evaluate_workspace, export_graph_png, GraphItem, GraphRenderOptions, ParsedStmt, TableData,
    Viewport,
};
use crate::history::{load_history, save_history, HistoryEntry};
use crate::math_engine::{eval_str, float_to_fraction, format_number, EvalContext};
use crate::units::convert_unit;

fn print_help() {
    println!(
        "boru-hesap - Börü OS Hesap Makinesi (Rust + GTK4 v2.0)\n\
         Modlar: Normal • Bilimsel • Desmos Grafik • Bluebook • Birimler • Kur Çevirici • Geçmiş\n\n\
         Kullanım:\n  \
           boru-hesap\n  \
           boru-hesap --eval \"<ifade>\" [--rad]\n\n\
         Seçenekler:\n  \
           --eval       Komut satırından ifade hesapla (trig, bit, istatistik, yüzde)\n  \
           --rad        --eval için radyan açısı kullan (varsayılan: derece)\n  \
           --check      GTK4 başlatmadan çevrimdışı duman testi çalıştır\n  \
           --help, -h   Bu yardım metnini göster"
    );
}

fn run_self_check() -> Result<(), String> {
    let ctx = EvalContext::new(true);

    // 1. Math engine core + implicit multiplication + percent + bitwise + stats + fractions
    let check_eq = |expr: &str, expected: f64| -> Result<(), String> {
        let got = eval_str(expr, &ctx)?;
        if (got - expected).abs() > 1e-6 {
            Err(format!("İfade '{expr}' -> beklenen {expected}, alınan {got}"))
        } else {
            Ok(())
        }
    };
    check_eq("2 + 3 * 4", 14.0)?;
    check_eq("sin(30)", 0.5)?;
    check_eq("(0xFF << 2) & 0x3FF", 1020.0)?;
    check_eq("3sin(30)", 1.5)?;
    check_eq("100 + 10%", 110.0)?;
    check_eq("200 - 25%", 150.0)?;
    check_eq("10 % 3", 1.0)?;
    check_eq("|-7| + 2", 9.0)?;
    check_eq("fact(5)", 120.0)?;
    if eval_str("fact(9999)", &ctx).is_ok() {
        return Err("fact(9999) güvenli şekilde reddedilmeliydi".into());
    }
    check_eq("mean([2, 4, 6, 8])", 5.0)?;
    check_eq("median([10, 2, 6, 4])", 5.0)?;
    check_eq("nCr(10, 3)", 120.0)?;
    check_eq("nPr(5, 2)", 20.0)?;
    check_eq("mad([1, 2, 3, 4, 5])", 1.2)?;
    if float_to_fraction(1.0 / 3.0) != Some((1, 3)) {
        return Err("Kesir dönüşümü 1/3 başarısız".into());
    }
    if float_to_fraction(-0.75) != Some((-3, 4)) {
        return Err("Negatif kesir dönüşümü -3/4 başarısız".into());
    }

    // 2. Desmos & Bluebook graph engine: roots, linear system intersection, regression, PNG export
    let vp = Viewport::default_centered();
    let items_parab = vec![GraphItem::new(1, "f(x) = x^2 - 4", 0)];
    let ev_p = evaluate_workspace(&items_parab, &TableData::default(), true, vp);
    let roots: Vec<f64> = ev_p
        .pois
        .iter()
        .filter(|p| p.y.abs() < 1e-3)
        .map(|p| p.x)
        .collect();
    if !roots.iter().any(|r| (r - 2.0).abs() < 0.05) || !roots.iter().any(|r| (r + 2.0).abs() < 0.05) {
        return Err(format!("Parabol kökleri (-2, 2) bulunamadı: {roots:?}"));
    }

    let items_sys = vec![
        GraphItem::new(1, "2x + 3y = 12", 0),
        GraphItem::new(2, "x - y = 1", 1),
    ];
    let ev_sys = evaluate_workspace(&items_sys, &TableData::default(), true, vp);
    let has_3_2 = ev_sys
        .pois
        .iter()
        .any(|p| (p.x - 3.0).abs() < 0.05 && (p.y - 2.0).abs() < 0.05);
    if !has_3_2 {
        return Err(format!("Sistem kesişimi (3, 2) bulunamadı: {:?}", ev_sys.pois));
    }

    // Linear regression
    let tbl = TableData {
        visible: true,
        points: vec![(0.0, 1.0), (1.0, 3.0), (2.0, 5.0), (3.0, 7.0)],
    };
    let ev_reg = evaluate_workspace(&[GraphItem::new(1, "y1 ~ m*x1 + b", 0)], &tbl, true, vp);
    let reg_ok = matches!(
        &ev_reg.rows[0].stmt,
        ParsedStmt::Regression { r2, .. } if *r2 > 0.999
    );
    if !reg_ok {
        return Err(format!("Doğrusal regresyon hatalı: {:?}", ev_reg.rows[0].stmt));
    }

    // PNG export smoke check
    let png_path = env::temp_dir().join(format!("boru-hesap-test-{}.png", std::process::id()));
    export_graph_png(
        &png_path,
        320,
        200,
        vp,
        &ev_p,
        &TableData::default(),
        GraphRenderOptions {
            show_grid: true,
            show_axes: true,
            dark: false,
            selected_poi: None,
        },
    )?;
    let png_len = fs::metadata(&png_path).map(|m| m.len()).unwrap_or(0);
    let _ = fs::remove_file(&png_path);
    if png_len < 200 {
        return Err("Grafik PNG çıktısı beklenmedik şekilde küçük".into());
    }

    // 3. Units
    if (convert_unit(2, 0, 1, 100.0) - 212.0).abs() > 1e-6 {
        return Err("100 C -> 212 F hatalı".into());
    }
    if (convert_unit(0, 3, 2, 1.0) - 1000.0).abs() > 1e-6 {
        return Err("1 km -> 1000 m hatalı".into());
    }
    if (convert_unit(3, 8, 7, 1.0) - 1024.0).abs() > 1e-6 {
        return Err("1 GiB -> 1024 MiB hatalı".into());
    }

    // 4. Currency (TCMB XML Unit=100 for JPY + Frankfurter JSON + manual override)
    let sample_xml = r#"<Tarih_Date>
        <Currency CurrencyCode="USD"><Unit>1</Unit><ForexSelling>35.2500</ForexSelling></Currency>
        <Currency CurrencyCode="JPY"><Unit>100</Unit><ForexSelling>23.5000</ForexSelling></Currency>
    </Tarih_Date>"#;
    let parsed_tcmb = parse_tcmb_xml(sample_xml);
    if (parsed_tcmb["USD"] - 35.25).abs() > 1e-6 || (parsed_tcmb["JPY"] - 0.235).abs() > 1e-6 {
        return Err(format!("TCMB XML ayrıştırma hatalı: {parsed_tcmb:?}"));
    }
    let sample_ff = r#"{"base":"TRY","rates":{"USD":0.025,"EUR":0.02}}"#;
    let parsed_ff = parse_frankfurter_json(sample_ff);
    if (parsed_ff["USD"] - 40.0).abs() > 1e-6 {
        return Err(format!("Frankfurter ayrıştırma hatalı: {parsed_ff:?}"));
    }
    let mut cst = CurrencyState::default();
    cst.rates_in_try.insert("USD".into(), 35.0);
    set_manual_rate(&mut cst, "USD", 40.0);
    if (convert_currency(&cst, 2.0, "USD", "TRY") - 80.0).abs() > 1e-6 {
        return Err("Manuel kur geçersiz kılma hatalı".into());
    }

    // 5. History atomic save/load + legacy JSON compatibility
    let hp = env::temp_dir().join(format!("boru-hesap-hist-{}.json", std::process::id()));
    save_history(&[HistoryEntry::new("6*7", "42", "Normal")], Some(&hp))?;
    let loaded = load_history(Some(&hp));
    if loaded.len() != 1 || loaded[0].result != "42" {
        return Err("Geçmiş kaydet/yükle hatalı".into());
    }
    fs::write(&hp, r#"[{"expr":"2+2","result":"4"}]"#).map_err(|e| e.to_string())?;
    let leg = load_history(Some(&hp));
    let _ = fs::remove_file(&hp);
    if leg.len() != 1 || leg[0].result != "4" {
        return Err("v1.0 eski geçmiş uyumluluğu başarısız".into());
    }

    // 6. Börü OS v2.0 CSS tokens
    for mode in ["light", "dark"] {
        let css = build_gtk4_css(mode);
        for tok in [
            "border: none;",
            "border-radius: 20px;",
            "min-height: 12px;",
            "9999px 0px 0px 9999px",
            ".boru-calc-display",
            ".boru-graph-canvas",
            ".boru-bluebook-pill",
        ] {
            if !css.contains(tok) {
                return Err(format!("CSS v2.0 token eksik ({mode}): {tok}"));
            }
        }
    }

    println!("[boru-hesap] self-check OK");
    Ok(())
}

fn main() -> ExitCode {
    let raw_args: Vec<String> = env::args().skip(1).collect();
    let mut eval_expr_arg: Option<String> = None;
    let mut degrees = true;

    let mut i = 0usize;
    while i < raw_args.len() {
        match raw_args[i].as_str() {
            "--help" | "-h" => {
                print_help();
                return ExitCode::SUCCESS;
            }
            "--check" => {
                return match run_self_check() {
                    Ok(()) => ExitCode::SUCCESS,
                    Err(e) => {
                        eprintln!("[boru-hesap] self-check FAILED: {e}");
                        ExitCode::FAILURE
                    }
                };
            }
            "--rad" => {
                degrees = false;
                i += 1;
            }
            "--eval" => {
                let Some(ex) = raw_args.get(i + 1) else {
                    eprintln!("[boru-hesap] --eval için ifade gerekli");
                    return ExitCode::FAILURE;
                };
                eval_expr_arg = Some(ex.clone());
                i += 2;
            }
            _ => i += 1,
        }
    }

    if let Some(ex) = eval_expr_arg {
        let ctx = EvalContext::new(degrees);
        return match eval_str(&ex, &ctx) {
            Ok(v) => {
                println!("{}", format_number(v));
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("[boru-hesap] Hata: {e}");
                ExitCode::FAILURE
            }
        };
    }

    let app = Application::builder()
        .application_id("org.boruos.hesap")
        .flags(gio::ApplicationFlags::NON_UNIQUE)
        .build();

    app.connect_startup(|_| {
        let _theme = ThemeController::install();
        std::mem::forget(_theme);
    });
    app.connect_activate(|a| {
        ui::build_and_present(a);
    });

    let exit = app.run_with_args::<&str>(&[]);
    if exit == gtk4::glib::ExitCode::SUCCESS {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn self_check_passes() {
        run_self_check().expect("boru-hesap self-check must succeed");
    }

    #[test]
    fn polar_and_circle_parse_cleanly() {
        let vp = Viewport::default_centered();
        let ev = evaluate_workspace(
            &[
                GraphItem::new(1, "x^2 + y^2 = 9", 0),
                GraphItem::new(2, "r = 3*sin(3*theta)", 1),
                GraphItem::new(3, "(cos(t), sin(t))", 2),
                GraphItem::new(4, "y <= x^2", 3),
            ],
            &TableData::default(),
            false,
            vp,
        );
        assert!(matches!(ev.rows[0].stmt, ParsedStmt::ImplicitEq { .. }));
        assert!(matches!(ev.rows[1].stmt, ParsedStmt::Polar { .. }));
        assert!(matches!(ev.rows[2].stmt, ParsedStmt::Parametric { .. }));
        assert!(matches!(ev.rows[3].stmt, ParsedStmt::Inequality { .. }));
    }
}
