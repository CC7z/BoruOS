//! Desmos & SAT Bluebook graphing engine: explicit, implicit (Marching Squares),
//! inequalities, polar, parametric, sliders, data tables, OLS regressions (with R^2),
//! 1-var solver, POI detection (roots, intercepts, extrema, 2D Newton intersections),
//! interactive Cairo renderer, PNG export, and presets.

use std::f64::consts::PI;
use std::fs::File;
use std::path::Path;

use gtk4::cairo::{Context, Format, ImageSurface};

use crate::math_engine::{
    eval_expr, expr_free_vars, format_number, normalize_expr, parse_expr, EvalContext, Expr,
    UserFunc,
};

/// Matte Börü OS graph palette (distinct, accessible on both Kum Beji & RAL 7016).
pub const GRAPH_COLORS: &[(f64, f64, f64)] = &[
    (0.784, 0.294, 0.192), // terracotta #C84B31
    (0.208, 0.325, 0.420), // slate blue #35536B
    (0.180, 0.369, 0.306), // forest sage #2E5E4E
    (0.549, 0.353, 0.169), // amber brown #8C5A2B
    (0.561, 0.204, 0.180), // deep rust #8F342E
    (0.369, 0.545, 0.494), // sage #5E8B7E
    (0.831, 0.608, 0.208), // ochre #D49B35
];

pub fn graph_color_hex(idx: usize) -> &'static str {
    const HEX: &[&str] = &[
        "#C84B31", "#35536B", "#2E5E4E", "#8C5A2B", "#8F342E", "#5E8B7E", "#D49B35",
    ];
    HEX[idx % HEX.len()]
}

#[derive(Clone, Copy, Debug)]
pub struct Viewport {
    pub x_min: f64,
    pub x_max: f64,
    pub y_min: f64,
    pub y_max: f64,
}

impl Viewport {
    pub fn default_centered() -> Self {
        Self {
            x_min: -10.0,
            x_max: 10.0,
            y_min: -6.5,
            y_max: 6.5,
        }
    }

    pub fn width(self) -> f64 {
        (self.x_max - self.x_min).max(1e-9)
    }

    pub fn height(self) -> f64 {
        (self.y_max - self.y_min).max(1e-9)
    }

    pub fn world_to_screen(self, x: f64, y: f64, w: f64, h: f64) -> (f64, f64) {
        let sx = (x - self.x_min) / self.width() * w;
        let sy = (self.y_max - y) / self.height() * h;
        (sx, sy)
    }

    pub fn screen_to_world(self, sx: f64, sy: f64, w: f64, h: f64) -> (f64, f64) {
        let x = self.x_min + (sx / w.max(1.0)) * self.width();
        let y = self.y_max - (sy / h.max(1.0)) * self.height();
        (x, y)
    }

    pub fn pan(&mut self, dx_px: f64, dy_px: f64, w: f64, h: f64) {
        let dx = dx_px / w.max(1.0) * self.width();
        let dy = dy_px / h.max(1.0) * self.height();
        self.x_min -= dx;
        self.x_max -= dx;
        self.y_min += dy;
        self.y_max += dy;
    }

    pub fn zoom_at(&mut self, factor: f64, cx_px: f64, cy_px: f64, w: f64, h: f64) {
        let f = factor.clamp(0.1, 10.0);
        let (wx, wy) = self.screen_to_world(cx_px, cy_px, w, h);
        self.x_min = wx - (wx - self.x_min) * f;
        self.x_max = wx + (self.x_max - wx) * f;
        self.y_min = wy - (wy - self.y_min) * f;
        self.y_max = wy + (self.y_max - wy) * f;
    }
}

#[derive(Clone, Debug)]
pub struct GraphItem {
    pub id: usize,
    pub raw: String,
    pub color_idx: usize,
    pub visible: bool,
    pub as_fraction: bool,
    pub slider_min: f64,
    pub slider_max: f64,
    pub slider_playing: bool,
    pub slider_dir: f64,
}

impl GraphItem {
    pub fn new(id: usize, raw: impl Into<String>, color_idx: usize) -> Self {
        Self {
            id,
            raw: raw.into(),
            color_idx,
            visible: true,
            as_fraction: false,
            slider_min: -10.0,
            slider_max: 10.0,
            slider_playing: false,
            slider_dir: 1.0,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct TableData {
    pub visible: bool,
    pub points: Vec<(f64, f64)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IneqOp {
    Lt,
    Le,
    Gt,
    Ge,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PoiKind {
    Root,
    YIntercept,
    Extremum,
    Intersection,
}

#[derive(Clone, Debug)]
pub struct Poi {
    pub x: f64,
    pub y: f64,
    pub kind: PoiKind,
}

#[derive(Clone, Debug)]
pub enum RegressionKind {
    Linear,
    Quadratic,
    Cubic,
    Exponential,
}

#[derive(Clone, Debug)]
pub enum ParsedStmt {
    Empty,
    VarAssign { name: String, value: Option<f64> },
    FuncDef { body: Expr, single_var_x: bool },
    ExplicitY { expr: Expr },
    ExplicitX { expr: Expr },
    ImplicitEq { lhs: Expr, rhs: Expr },
    Inequality { lhs: Expr, rhs: Expr, op: IneqOp },
    Polar { expr: Expr },
    Parametric { x_expr: Expr, y_expr: Expr, t_min: f64, t_max: f64 },
    PointLiteral { x: f64, y: f64 },
    Solve1Var { roots: Vec<f64> },
    Regression {
        kind: RegressionKind,
        params: Vec<(String, f64)>,
        r2: f64,
        curve_expr: Expr,
    },
    Scalar { value: f64 },
    Error(String),
}

#[derive(Clone, Debug)]
pub struct EvaluatedRow {
    pub id: usize,
    pub color_idx: usize,
    pub visible: bool,
    pub stmt: ParsedStmt,
}

#[derive(Clone, Debug)]
pub struct GraphEvaluation {
    pub ctx: EvalContext,
    pub rows: Vec<EvaluatedRow>,
    pub pois: Vec<Poi>,
}

pub struct GraphPreset {
    pub name: &'static str,
    pub exprs: &'static [&'static str],
    pub table_points: &'static [(f64, f64)],
    pub viewport: Viewport,
}

pub fn graph_presets() -> Vec<GraphPreset> {
    vec![
        GraphPreset {
            name: "Parabol & Kökler",
            exprs: &["f(x) = x^2 - 4", "y = x - 1"],
            table_points: &[],
            viewport: Viewport { x_min: -8.0, x_max: 8.0, y_min: -6.0, y_max: 8.0 },
        },
        GraphPreset {
            name: "Trigonometri",
            exprs: &["a = 2", "b = 1", "y = a*sin(b*x)"],
            table_points: &[],
            viewport: Viewport { x_min: -10.0, x_max: 10.0, y_min: -4.0, y_max: 4.0 },
        },
        GraphPreset {
            name: "Çember & Doğru",
            exprs: &["x^2 + y^2 = 9", "2x + y = 3"],
            table_points: &[],
            viewport: Viewport { x_min: -6.0, x_max: 6.0, y_min: -4.5, y_max: 4.5 },
        },
        GraphPreset {
            name: "Gül Eğrisi",
            exprs: &["r = 4*sin(3*theta)"],
            table_points: &[],
            viewport: Viewport { x_min: -6.0, x_max: 6.0, y_min: -5.0, y_max: 5.0 },
        },
        GraphPreset {
            name: "Regresyon",
            exprs: &["y1 ~ m*x1 + b"],
            table_points: &[(0.0, 1.2), (1.0, 3.1), (2.0, 4.9), (3.0, 7.2), (4.0, 9.0)],
            viewport: Viewport { x_min: -1.0, x_max: 6.0, y_min: -1.0, y_max: 11.0 },
        },
        GraphPreset {
            name: "Sistem Çözümü",
            exprs: &["2x + 3y = 12", "x - y = 1"],
            table_points: &[],
            viewport: Viewport { x_min: -2.0, x_max: 8.0, y_min: -2.0, y_max: 6.0 },
        },
    ]
}

fn split_top_level_comma(s: &str) -> Option<(String, String)> {
    let mut depth = 0i32;
    for (idx, ch) in s.char_indices() {
        match ch {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            ',' if depth == 0 => {
                return Some((s[..idx].trim().to_string(), s[idx + 1..].trim().to_string()));
            }
            _ => {}
        }
    }
    None
}

fn detect_ineq(norm: &str) -> Option<(String, IneqOp, String)> {
    for (tok, op) in [
        ("<=", IneqOp::Le),
        (">=", IneqOp::Ge),
        ("<", IneqOp::Lt),
        (">", IneqOp::Gt),
    ] {
        if let Some(pos) = norm.find(tok) {
            // Avoid mistaking `<<` / `>>` bit shifts for inequalities
            if tok == "<" && norm[pos..].starts_with("<<") {
                continue;
            }
            if tok == ">" && norm[pos..].starts_with(">>") {
                continue;
            }
            if pos > 0 && (norm.as_bytes()[pos - 1] == b'<' || norm.as_bytes()[pos - 1] == b'>') {
                continue;
            }
            let lhs = norm[..pos].trim().to_string();
            let rhs = norm[pos + tok.len()..].trim().to_string();
            if !lhs.is_empty() && !rhs.is_empty() {
                return Some((lhs, op, rhs));
            }
        }
    }
    None
}

fn parse_func_lhs(lhs: &str) -> Option<(String, Vec<String>)> {
    let open = lhs.find('(')?;
    if !lhs.ends_with(')') {
        return None;
    }
    let name = lhs[..open].trim();
    if name.is_empty()
        || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        || name.chars().next()?.is_ascii_digit()
    {
        return None;
    }
    let params_str = &lhs[open + 1..lhs.len() - 1];
    let params: Vec<String> = params_str
        .split(',')
        .map(|p| p.trim().to_string())
        .filter(|p| !p.is_empty())
        .collect();
    if params.is_empty() {
        return None;
    }
    Some((name.to_string(), params))
}

fn is_plain_ident(s: &str) -> bool {
    let mut chars = s.chars();
    let Some(first) = chars.next() else { return false };
    (first.is_ascii_alphabetic() || first == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

pub fn evaluate_workspace(
    items: &[GraphItem],
    table: &TableData,
    degrees: bool,
    vp: Viewport,
) -> GraphEvaluation {
    let mut ctx = EvalContext::new(degrees);
    if !table.points.is_empty() {
        let xs: Vec<f64> = table.points.iter().map(|p| p.0).collect();
        let ys: Vec<f64> = table.points.iter().map(|p| p.1).collect();
        ctx.lists.insert("x1".into(), xs);
        ctx.lists.insert("y1".into(), ys);
    }

    // Pass 1: Variable assignments & function definitions (resolve sliders first!)
    for item in items {
        let raw = item.raw.trim();
        if raw.is_empty() || raw.contains('~') || raw.contains('<') || raw.contains('>') {
            continue;
        }
        let norm = normalize_expr(raw);
        if let Some((lhs, rhs)) = norm.split_once('=') {
            let l = lhs.trim();
            let r = rhs.trim();
            if is_plain_ident(l) && !matches!(l, "x" | "y" | "r" | "theta" | "t") {
                if let Ok(val) = parse_expr(r, &ctx).and_then(|e| eval_expr(&e, &ctx)) {
                    ctx.vars.insert(l.to_string(), val);
                }
            } else if let Some((fname, params)) = parse_func_lhs(l) {
                let mut temp_ctx = ctx.clone();
                for p in &params {
                    temp_ctx.vars.entry(p.clone()).or_insert(0.0);
                }
                if let Ok(body) = parse_expr(r, &temp_ctx) {
                    ctx.funcs.insert(fname, UserFunc { params, body });
                }
            }
        }
    }

    // Pass 2: Full classification & regression solving
    let mut rows: Vec<EvaluatedRow> = Vec::new();
    for item in items {
        let stmt = classify_and_eval_row(&item.raw, &mut ctx, table, vp);
        rows.push(EvaluatedRow {
            id: item.id,
            color_idx: item.color_idx,
            visible: item.visible,
            stmt,
        });
    }

    // Pass 3: Compute Points of Interest (roots, y-intercepts, extrema, intersections)
    let pois = compute_pois(&rows, &ctx, vp);

    GraphEvaluation { ctx, rows, pois }
}

fn classify_and_eval_row(
    raw: &str,
    ctx: &mut EvalContext,
    table: &TableData,
    vp: Viewport,
) -> ParsedStmt {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return ParsedStmt::Empty;
    }
    let norm = normalize_expr(trimmed);

    // Regression: `y1 ~ ...`
    if norm.contains('~') && norm.contains("y1") && norm.contains("x1") {
        return fit_regression(&norm, table, ctx);
    }

    // Inequality: `<`, `<=`, `>`, `>=`
    if let Some((lhs_s, op, rhs_s)) = detect_ineq(&norm) {
        let Ok(lhs) = parse_expr(&lhs_s, ctx) else {
            return ParsedStmt::Error("Eşitsizlik sol tarafı geçersiz".into());
        };
        let Ok(rhs) = parse_expr(&rhs_s, ctx) else {
            return ParsedStmt::Error("Eşitsizlik sağ tarafı geçersiz".into());
        };
        return ParsedStmt::Inequality { lhs, rhs, op };
    }

    // Tuple: Point `(2, 3)` OR Parametric `(cos(t), sin(t))`
    if norm.starts_with('(') && norm.ends_with(')') {
        if let Some((a, b)) = split_top_level_comma(&norm[1..norm.len() - 1]) {
            let mut pctx = ctx.clone();
            pctx.vars.entry("t".into()).or_insert(0.0);
            if let (Ok(xe), Ok(ye)) = (parse_expr(&a, &pctx), parse_expr(&b, &pctx)) {
                let fvars_x = expr_free_vars(&xe, &[]);
                let fvars_y = expr_free_vars(&ye, &[]);
                if fvars_x.iter().any(|v| v == "t") || fvars_y.iter().any(|v| v == "t") {
                    return ParsedStmt::Parametric {
                        x_expr: xe,
                        y_expr: ye,
                        t_min: 0.0,
                        t_max: 2.0 * PI,
                    };
                }
                if let (Ok(xv), Ok(yv)) = (eval_expr(&xe, ctx), eval_expr(&ye, ctx)) {
                    return ParsedStmt::PointLiteral { x: xv, y: yv };
                }
            }
        }
    }

    // Assignment / Equation `lhs = rhs`
    if let Some((lhs_s, rhs_s)) = norm.split_once('=') {
        let l = lhs_s.trim();
        let r = rhs_s.trim();

        // Polar: `r = f(theta)`
        if l == "r" {
            let mut pctx = ctx.clone();
            pctx.vars.entry("theta".into()).or_insert(0.0);
            return match parse_expr(r, &pctx) {
                Ok(expr) => ParsedStmt::Polar { expr },
                Err(e) => ParsedStmt::Error(e),
            };
        }

        // Variable slider assignment: `a = 2`
        if is_plain_ident(l) && !matches!(l, "x" | "y" | "theta" | "t") {
            let val = parse_expr(r, ctx).and_then(|e| eval_expr(&e, ctx)).ok();
            return ParsedStmt::VarAssign {
                name: l.to_string(),
                value: val,
            };
        }

        // Function definition: `f(x) = ...`
        if let Some((fname, params)) = parse_func_lhs(l) {
            let mut fctx = ctx.clone();
            for p in &params {
                fctx.vars.entry(p.clone()).or_insert(0.0);
            }
            return match parse_expr(r, &fctx) {
                Ok(body) => {
                    let single_var_x = params.len() == 1;
                    ctx.funcs.insert(
                        fname.clone(),
                        UserFunc {
                            params,
                            body: body.clone(),
                        },
                    );
                    ParsedStmt::FuncDef {
                        body,
                        single_var_x,
                    }
                }
                Err(e) => ParsedStmt::Error(e),
            };
        }

        // Explicit `y = expr(x)`
        if l == "y" {
            let mut ectx = ctx.clone();
            ectx.vars.entry("x".into()).or_insert(0.0);
            return match parse_expr(r, &ectx) {
                Ok(expr) => ParsedStmt::ExplicitY { expr },
                Err(e) => ParsedStmt::Error(e),
            };
        }

        // Explicit `x = expr(y)`
        if l == "x" {
            let mut ectx = ctx.clone();
            ectx.vars.entry("y".into()).or_insert(0.0);
            return match parse_expr(r, &ectx) {
                Ok(expr) => ParsedStmt::ExplicitX { expr },
                Err(e) => ParsedStmt::Error(e),
            };
        }

        // General equation: either 1-var solver (`x^2 - 4 = 0`) or implicit 2D (`x^2+y^2=9`)
        let mut gctx = ctx.clone();
        gctx.vars.entry("x".into()).or_insert(0.0);
        gctx.vars.entry("y".into()).or_insert(0.0);
        let lhs_e = match parse_expr(l, &gctx) {
            Ok(e) => e,
            Err(e) => return ParsedStmt::Error(e),
        };
        let rhs_e = match parse_expr(r, &gctx) {
            Ok(e) => e,
            Err(e) => return ParsedStmt::Error(e),
        };
        let mut fv = expr_free_vars(&lhs_e, &[]);
        fv.extend(expr_free_vars(&rhs_e, &[]));
        let has_x = fv.iter().any(|v| v == "x");
        let has_y = fv.iter().any(|v| v == "y");
        if has_x && !has_y {
            let roots = solve_1var_roots(&lhs_e, &rhs_e, ctx, vp.x_min.min(-50.0), vp.x_max.max(50.0));
            return ParsedStmt::Solve1Var { roots };
        }
        return ParsedStmt::ImplicitEq {
            lhs: lhs_e,
            rhs: rhs_e,
        };
    }

    // Bare expression: plot as `y = expr` if it references `x`, otherwise evaluate scalar
    let mut ectx = ctx.clone();
    ectx.vars.entry("x".into()).or_insert(0.0);
    match parse_expr(&norm, &ectx) {
        Ok(expr) => {
            let fv = expr_free_vars(&expr, &[]);
            if fv.iter().any(|v| v == "x") {
                ParsedStmt::ExplicitY { expr }
            } else {
                match eval_expr(&expr, ctx) {
                    Ok(v) => ParsedStmt::Scalar { value: v },
                    Err(e) => ParsedStmt::Error(e),
                }
            }
        }
        Err(e) => ParsedStmt::Error(e),
    }
}

fn eval_xy(expr: &Expr, base: &EvalContext, x: f64, y: f64) -> Option<f64> {
    let mut c = base.clone();
    c.vars.insert("x".into(), x);
    c.vars.insert("y".into(), y);
    eval_expr(expr, &c).ok()
}

fn eval_x(expr: &Expr, base: &EvalContext, x: f64) -> Option<f64> {
    let mut c = base.clone();
    c.vars.insert("x".into(), x);
    eval_expr(expr, &c).ok()
}

fn eval_var(expr: &Expr, base: &EvalContext, var: &str, v: f64) -> Option<f64> {
    let mut c = base.clone();
    c.vars.insert(var.into(), v);
    eval_expr(expr, &c).ok()
}

fn solve_1var_roots(lhs: &Expr, rhs: &Expr, ctx: &EvalContext, x_min: f64, x_max: f64) -> Vec<f64> {
    let f = |x: f64| -> Option<f64> {
        let l = eval_x(lhs, ctx, x)?;
        let r = eval_x(rhs, ctx, x)?;
        Some(l - r)
    };
    scan_roots(f, x_min, x_max, 600)
}

fn scan_roots<F: Fn(f64) -> Option<f64>>(f: F, x_min: f64, x_max: f64, steps: usize) -> Vec<f64> {
    let mut roots = Vec::new();
    let dx = (x_max - x_min) / (steps as f64);
    let mut prev_x = x_min;
    let mut prev_y = f(prev_x);
    for i in 1..=steps {
        let x = x_min + (i as f64) * dx;
        let y = f(x);
        if let (Some(py), Some(cy)) = (prev_y, y) {
            if cy.abs() < 1e-11 {
                push_unique_f64(&mut roots, x, 1e-4);
            } else if py * cy < 0.0 && (py - cy).abs() < 1e4 {
                let mut lo = prev_x;
                let mut hi = x;
                let mut flo = py;
                for _ in 0..32 {
                    let mid = (lo + hi) * 0.5;
                    let Some(fmid) = f(mid) else { break };
                    if fmid.abs() < 1e-11 {
                        lo = mid;
                        hi = mid;
                        break;
                    }
                    if flo * fmid < 0.0 {
                        hi = mid;
                    } else {
                        lo = mid;
                        flo = fmid;
                    }
                }
                let root = (lo + hi) * 0.5;
                if let Some(fr) = f(root) {
                    if fr.abs() < 1e-3 {
                        push_unique_f64(&mut roots, if root.abs() < 1e-10 { 0.0 } else { root }, 1e-4);
                    }
                }
            }
        }
        prev_x = x;
        prev_y = y;
    }
    roots
}

fn push_unique_f64(vec: &mut Vec<f64>, val: f64, tol: f64) {
    if !vec.iter().any(|&v| (v - val).abs() < tol) {
        vec.push(val);
    }
}

fn push_unique_poi(pois: &mut Vec<Poi>, p: Poi) {
    if !p.x.is_finite() || !p.y.is_finite() {
        return;
    }
    if !pois.iter().any(|e| (e.x - p.x).abs() < 0.05 && (e.y - p.y).abs() < 0.05) {
        pois.push(p);
    }
}

fn compute_pois(rows: &[EvaluatedRow], ctx: &EvalContext, vp: Viewport) -> Vec<Poi> {
    let mut pois = Vec::new();
    let mut explicits: Vec<&Expr> = Vec::new();
    let mut implicits: Vec<(&Expr, &Expr)> = Vec::new();

    for row in rows {
        if !row.visible {
            continue;
        }
        match &row.stmt {
            ParsedStmt::ExplicitY { expr } => explicits.push(expr),
            ParsedStmt::FuncDef { body, single_var_x: true, .. } => explicits.push(body),
            ParsedStmt::ImplicitEq { lhs, rhs } => implicits.push((lhs, rhs)),
            _ => {}
        }
    }

    // Roots, y-intercepts & local extrema for explicit curves
    for expr in &explicits {
        if vp.x_min <= 0.0 && vp.x_max >= 0.0 {
            if let Some(y0) = eval_x(expr, ctx, 0.0) {
                if y0 >= vp.y_min && y0 <= vp.y_max {
                    push_unique_poi(&mut pois, Poi { x: 0.0, y: y0, kind: PoiKind::YIntercept });
                }
            }
        }
        for r in scan_roots(|x| eval_x(expr, ctx, x), vp.x_min, vp.x_max, 240) {
            push_unique_poi(&mut pois, Poi { x: r, y: 0.0, kind: PoiKind::Root });
        }
        // Derivative sign change for extrema
        let h = vp.width() / 2000.0;
        let deriv = |x: f64| -> Option<f64> {
            let ym = eval_x(expr, ctx, x - h)?;
            let yp = eval_x(expr, ctx, x + h)?;
            Some((yp - ym) / (2.0 * h))
        };
        for ex in scan_roots(deriv, vp.x_min, vp.x_max, 180) {
            if let Some(ey) = eval_x(expr, ctx, ex) {
                if ey >= vp.y_min && ey <= vp.y_max {
                    push_unique_poi(&mut pois, Poi { x: ex, y: ey, kind: PoiKind::Extremum });
                }
            }
        }
    }

    // Explicit-explicit intersections
    for i in 0..explicits.len() {
        for j in (i + 1)..explicits.len() {
            let diff = |x: f64| Some(eval_x(explicits[i], ctx, x)? - eval_x(explicits[j], ctx, x)?);
            for ix in scan_roots(diff, vp.x_min, vp.x_max, 240) {
                if let Some(iy) = eval_x(explicits[i], ctx, ix) {
                    if iy >= vp.y_min && iy <= vp.y_max {
                        push_unique_poi(&mut pois, Poi { x: ix, y: iy, kind: PoiKind::Intersection });
                    }
                }
            }
        }
    }

    // Implicit-implicit intersections (grid-seeded 2D Newton-Raphson)
    for i in 0..implicits.len() {
        for j in (i + 1)..implicits.len() {
            let f1 = |x: f64, y: f64| Some(eval_xy(implicits[i].0, ctx, x, y)? - eval_xy(implicits[i].1, ctx, x, y)?);
            let f2 = |x: f64, y: f64| Some(eval_xy(implicits[j].0, ctx, x, y)? - eval_xy(implicits[j].1, ctx, x, y)?);
            for gx in 0..8 {
                for gy in 0..8 {
                    let sx = vp.x_min + (gx as f64 + 0.5) * vp.width() / 8.0;
                    let sy = vp.y_min + (gy as f64 + 0.5) * vp.height() / 8.0;
                    if let Some((ix, iy)) = newton_2d(f1, f2, sx, sy) {
                        if ix >= vp.x_min && ix <= vp.x_max && iy >= vp.y_min && iy <= vp.y_max {
                            push_unique_poi(&mut pois, Poi { x: ix, y: iy, kind: PoiKind::Intersection });
                        }
                    }
                }
            }
        }
    }

    pois
}

fn newton_2d<F1, F2>(f1: F1, f2: F2, mut x: f64, mut y: f64) -> Option<(f64, f64)>
where
    F1: Fn(f64, f64) -> Option<f64>,
    F2: Fn(f64, f64) -> Option<f64>,
{
    let h = 1e-5;
    for _ in 0..24 {
        let v1 = f1(x, y)?;
        let v2 = f2(x, y)?;
        if v1.abs() < 1e-8 && v2.abs() < 1e-8 {
            return Some((
                if x.abs() < 1e-9 { 0.0 } else { x },
                if y.abs() < 1e-9 { 0.0 } else { y },
            ));
        }
        let j11 = (f1(x + h, y)? - f1(x - h, y)?) / (2.0 * h);
        let j12 = (f1(x, y + h)? - f1(x, y - h)?) / (2.0 * h);
        let j21 = (f2(x + h, y)? - f2(x - h, y)?) / (2.0 * h);
        let j22 = (f2(x, y + h)? - f2(x, y - h)?) / (2.0 * h);
        let det = j11 * j22 - j12 * j21;
        if det.abs() < 1e-12 {
            return None;
        }
        let dx = (v1 * j22 - v2 * j12) / det;
        let dy = (j11 * v2 - j21 * v1) / det;
        x -= dx;
        y -= dy;
        if !x.is_finite() || !y.is_finite() || x.abs() > 1e6 || y.abs() > 1e6 {
            return None;
        }
        if dx.abs() < 1e-9 && dy.abs() < 1e-9 {
            return if f1(x, y)?.abs() < 1e-6 && f2(x, y)?.abs() < 1e-6 {
                Some((
                    if x.abs() < 1e-9 { 0.0 } else { x },
                    if y.abs() < 1e-9 { 0.0 } else { y },
                ))
            } else {
                None
            };
        }
    }
    None
}

/// Ordinary least squares solver for linear, quadratic, cubic, and exponential regressions.
fn fit_regression(norm: &str, table: &TableData, ctx: &mut EvalContext) -> ParsedStmt {
    if table.points.len() < 2 {
        return ParsedStmt::Error("Regresyon için tabloda en az 2 nokta gerekli".into());
    }
    let rhs = norm.split('~').nth(1).unwrap_or("").replace(' ', "");
    let pts = &table.points;
    let ys: Vec<f64> = pts.iter().map(|p| p.1).collect();
    let y_mean = ys.iter().sum::<f64>() / ys.len() as f64;
    let ss_tot: f64 = ys.iter().map(|y| (y - y_mean).powi(2)).sum();

    if rhs.contains("^x1") {
        // Exponential: y = a * b^x  => ln(y) = ln(a) + x * ln(b)
        let pos: Vec<(f64, f64)> = pts.iter().copied().filter(|p| p.1 > 0.0).collect();
        if pos.len() < 2 {
            return ParsedStmt::Error("Üstel regresyon için y1 > 0 noktalar gerekli".into());
        }
        let log_pts: Vec<(f64, f64)> = pos.iter().map(|p| (p.0, p.1.ln())).collect();
        let Some(coeffs) = fit_poly(&log_pts, 1) else {
            return ParsedStmt::Error("Üstel uyum hesaplanamadı".into());
        };
        let a = coeffs[0].exp();
        let b = coeffs[1].exp();
        let ss_res: f64 = pts.iter().map(|p| (p.1 - a * b.powf(p.0)).powi(2)).sum();
        let r2 = if ss_tot > 0.0 { (1.0 - ss_res / ss_tot).clamp(0.0, 1.0) } else { 1.0 };
        ctx.vars.insert("a".into(), a);
        ctx.vars.insert("b".into(), b);
        let curve = parse_expr(&format!("({a})*({b})^x"), ctx).unwrap_or(Expr::Num(0.0));
        return ParsedStmt::Regression {
            kind: RegressionKind::Exponential,
            params: vec![("a".into(), a), ("b".into(), b)],
            r2,
            curve_expr: curve,
        };
    }

    let deg = if rhs.contains("x1^3") {
        3
    } else if rhs.contains("x1^2") {
        2
    } else {
        1
    };
    if pts.len() <= deg {
        return ParsedStmt::Error(format!("{deg}. derece regresyon için en az {} nokta gerekli", deg + 1));
    }
    let Some(c) = fit_poly(pts, deg) else {
        return ParsedStmt::Error("Matris tekil (farklı x1 değerleri girin)".into());
    };
    let pred = |x: f64| -> f64 {
        c.iter().enumerate().map(|(p, &cf)| cf * x.powi(p as i32)).sum()
    };
    let ss_res: f64 = pts.iter().map(|p| (p.1 - pred(p.0)).powi(2)).sum();
    let r2 = if ss_tot > 0.0 { (1.0 - ss_res / ss_tot).clamp(0.0, 1.0) } else { 1.0 };

    let (kind, params, expr_str) = match deg {
        1 => {
            ctx.vars.insert("b".into(), c[0]);
            ctx.vars.insert("m".into(), c[1]);
            (
                RegressionKind::Linear,
                vec![("m".into(), c[1]), ("b".into(), c[0])],
                format!("({})*x + ({})", c[1], c[0]),
            )
        }
        2 => {
            ctx.vars.insert("c".into(), c[0]);
            ctx.vars.insert("b".into(), c[1]);
            ctx.vars.insert("a".into(), c[2]);
            (
                RegressionKind::Quadratic,
                vec![("a".into(), c[2]), ("b".into(), c[1]), ("c".into(), c[0])],
                format!("({})*x^2 + ({})*x + ({})", c[2], c[1], c[0]),
            )
        }
        _ => {
            ctx.vars.insert("d".into(), c[0]);
            ctx.vars.insert("c".into(), c[1]);
            ctx.vars.insert("b".into(), c[2]);
            ctx.vars.insert("a".into(), c[3]);
            (
                RegressionKind::Cubic,
                vec![("a".into(), c[3]), ("b".into(), c[2]), ("c".into(), c[1]), ("d".into(), c[0])],
                format!("({})*x^3 + ({})*x^2 + ({})*x + ({})", c[3], c[2], c[1], c[0]),
            )
        }
    };
    let curve_expr = parse_expr(&expr_str, ctx).unwrap_or(Expr::Num(0.0));
    ParsedStmt::Regression {
        kind,
        params,
        r2,
        curve_expr,
    }
}

fn fit_poly(pts: &[(f64, f64)], deg: usize) -> Option<Vec<f64>> {
    let m = deg + 1;
    let mut mat = vec![vec![0.0_f64; m + 1]; m];
    for (i, row) in mat.iter_mut().enumerate() {
        for (j, cell) in row.iter_mut().enumerate().take(m) {
            *cell = pts.iter().map(|p| p.0.powi((i + j) as i32)).sum();
        }
        row[m] = pts.iter().map(|p| p.1 * p.0.powi(i as i32)).sum();
    }
    // Gaussian elimination with partial pivoting
    for col in 0..m {
        let mut pivot = col;
        for row in (col + 1)..m {
            if mat[row][col].abs() > mat[pivot][col].abs() {
                pivot = row;
            }
        }
        if mat[pivot][col].abs() < 1e-12 {
            return None;
        }
        mat.swap(col, pivot);
        let div = mat[col][col];
        for cell in &mut mat[col][col..=m] {
            *cell /= div;
        }
        for row in 0..m {
            if row == col {
                continue;
            }
            let factor = mat[row][col];
            for j in col..=m {
                mat[row][j] -= factor * mat[col][j];
            }
        }
    }
    Some(mat.into_iter().map(|r| r[m]).collect())
}

fn nice_step(range: f64, target_ticks: f64) -> f64 {
    let rough = range / target_ticks.max(1.0);
    let pow10 = 10.0_f64.powf(rough.log10().floor());
    let frac = rough / pow10;
    let mult = if frac <= 1.5 {
        1.0
    } else if frac <= 3.5 {
        2.0
    } else if frac <= 7.5 {
        5.0
    } else {
        10.0
    };
    mult * pow10
}

#[derive(Clone, Copy, Debug)]
pub struct GraphRenderOptions {
    pub show_grid: bool,
    pub show_axes: bool,
    pub dark: bool,
    pub selected_poi: Option<usize>,
}

struct PlotSurface<'a> {
    cr: &'a Context,
    w: f64,
    h: f64,
    vp: Viewport,
    ctx: &'a EvalContext,
}

pub fn render_graph_to_cairo(
    cr: &Context,
    w: f64,
    h: f64,
    vp: Viewport,
    eval: &GraphEvaluation,
    table: &TableData,
    opts: GraphRenderOptions,
) {
    if w < 10.0 || h < 10.0 {
        return;
    }
    let (bg, grid_c, axis_c, text_c) = if opts.dark {
        (
            (0.192, 0.216, 0.231),
            (0.280, 0.305, 0.322),
            (0.741, 0.702, 0.655),
            (0.949, 0.902, 0.847),
        )
    } else {
        (
            (0.949, 0.902, 0.847),
            (0.865, 0.805, 0.735),
            (0.361, 0.388, 0.408),
            (0.169, 0.188, 0.200),
        )
    };

    cr.set_source_rgb(bg.0, bg.1, bg.2);
    cr.rectangle(0.0, 0.0, w, h);
    let _ = cr.fill();

    // Adaptive grid
    let step_x = nice_step(vp.width(), 10.0);
    let step_y = nice_step(vp.height(), 8.0);
    if opts.show_grid {
        cr.set_source_rgb(grid_c.0, grid_c.1, grid_c.2);
        cr.set_line_width(1.0);
        let mut gx = (vp.x_min / step_x).floor() * step_x;
        while gx <= vp.x_max {
            let (sx, _) = vp.world_to_screen(gx, 0.0, w, h);
            cr.move_to(sx, 0.0);
            cr.line_to(sx, h);
            gx += step_x;
        }
        let mut gy = (vp.y_min / step_y).floor() * step_y;
        while gy <= vp.y_max {
            let (_, sy) = vp.world_to_screen(0.0, gy, w, h);
            cr.move_to(0.0, sy);
            cr.line_to(w, sy);
            gy += step_y;
        }
        let _ = cr.stroke();
    }

    // Axes & tick labels
    if opts.show_axes {
        let (ox, oy) = vp.world_to_screen(0.0, 0.0, w, h);
        cr.set_source_rgb(axis_c.0, axis_c.1, axis_c.2);
        cr.set_line_width(1.8);
        if oy >= 0.0 && oy <= h {
            cr.move_to(0.0, oy);
            cr.line_to(w, oy);
            let _ = cr.stroke();
        }
        if ox >= 0.0 && ox <= w {
            cr.move_to(ox, 0.0);
            cr.line_to(ox, h);
            let _ = cr.stroke();
        }
        cr.select_font_face("JetBrains Mono", gtk4::cairo::FontSlant::Normal, gtk4::cairo::FontWeight::Normal);
        cr.set_font_size(10.0);
        let label_y = oy.clamp(14.0, h - 8.0) + 12.0;
        let mut gx = (vp.x_min / step_x).floor() * step_x;
        while gx <= vp.x_max {
            if gx.abs() > step_x * 0.05 {
                let (sx, _) = vp.world_to_screen(gx, 0.0, w, h);
                cr.move_to(sx + 2.0, label_y.min(h - 4.0));
                let _ = cr.show_text(&format_number(gx));
            }
            gx += step_x;
        }
        let label_x = ox.clamp(6.0, w - 38.0) + 4.0;
        let mut gy = (vp.y_min / step_y).floor() * step_y;
        while gy <= vp.y_max {
            if gy.abs() > step_y * 0.05 {
                let (_, sy) = vp.world_to_screen(0.0, gy, w, h);
                cr.move_to(label_x, (sy - 3.0).max(12.0));
                let _ = cr.show_text(&format_number(gy));
            }
            gy += step_y;
        }
    }

    let surf = PlotSurface {
        cr,
        w,
        h,
        vp,
        ctx: &eval.ctx,
    };

    // Plot curves & inequalities
    for row in &eval.rows {
        if !row.visible {
            continue;
        }
        let col = GRAPH_COLORS[row.color_idx % GRAPH_COLORS.len()];
        match &row.stmt {
            ParsedStmt::ExplicitY { expr }
            | ParsedStmt::FuncDef { body: expr, single_var_x: true, .. }
            | ParsedStmt::Regression { curve_expr: expr, .. } => {
                draw_explicit_y(&surf, expr, col, 2.4, false);
            }
            ParsedStmt::ExplicitX { expr } => {
                draw_explicit_x(&surf, expr, col);
            }
            ParsedStmt::Polar { expr } => {
                draw_polar(&surf, expr, col);
            }
            ParsedStmt::Parametric { x_expr, y_expr, t_min, t_max } => {
                draw_parametric(&surf, x_expr, y_expr, *t_min, *t_max, col);
            }
            ParsedStmt::ImplicitEq { lhs, rhs } => {
                draw_implicit(&surf, lhs, rhs, col, false);
            }
            ParsedStmt::Inequality { lhs, rhs, op } => {
                draw_inequality_shade(&surf, lhs, rhs, *op, col);
                let dashed = matches!(op, IneqOp::Lt | IneqOp::Gt);
                draw_implicit(&surf, lhs, rhs, col, dashed);
            }
            ParsedStmt::PointLiteral { x, y } => {
                let (sx, sy) = vp.world_to_screen(*x, *y, w, h);
                cr.set_source_rgb(col.0, col.1, col.2);
                cr.arc(sx, sy, 5.0, 0.0, 2.0 * PI);
                let _ = cr.fill();
            }
            _ => {}
        }
    }

    // Table scatter points
    if !table.points.is_empty() {
        let col = GRAPH_COLORS[2];
        cr.set_source_rgb(col.0, col.1, col.2);
        for &(px, py) in &table.points {
            let (sx, sy) = vp.world_to_screen(px, py, w, h);
            cr.arc(sx, sy, 4.5, 0.0, 2.0 * PI);
            let _ = cr.fill();
        }
    }

    // Points of Interest (roots, intercepts, extrema, intersections)
    for (idx, poi) in eval.pois.iter().enumerate() {
        let (sx, sy) = vp.world_to_screen(poi.x, poi.y, w, h);
        if sx < -10.0 || sx > w + 10.0 || sy < -10.0 || sy > h + 10.0 {
            continue;
        }
        let is_sel = opts.selected_poi == Some(idx);
        let r = if is_sel { 6.0 } else { 3.8 };
        cr.set_source_rgb(axis_c.0, axis_c.1, axis_c.2);
        if is_sel {
            cr.set_source_rgb(0.784, 0.294, 0.192);
        }
        cr.arc(sx, sy, r, 0.0, 2.0 * PI);
        let _ = cr.fill();

        if is_sel {
            let kind_lbl = match poi.kind {
                PoiKind::Root => "Kök",
                PoiKind::YIntercept => "Y-Kes",
                PoiKind::Extremum => "Tepe",
                PoiKind::Intersection => "Kesişim",
            };
            let txt = format!("{kind_lbl}: ({}, {})", format_number(poi.x), format_number(poi.y));
            let bw = (txt.chars().count() as f64) * 7.2 + 14.0;
            let bx = (sx + 10.0).min(w - bw - 6.0);
            let by = (sy - 26.0).max(6.0);
            cr.set_source_rgba(bg.0, bg.1, bg.2, 0.96);
            cr.rectangle(bx, by, bw, 20.0);
            let _ = cr.fill();
            cr.set_source_rgb(text_c.0, text_c.1, text_c.2);
            cr.set_font_size(11.0);
            cr.move_to(bx + 7.0, by + 14.0);
            let _ = cr.show_text(&txt);
        }
    }
}

fn draw_explicit_y(
    surf: &PlotSurface<'_>,
    expr: &Expr,
    col: (f64, f64, f64),
    lw: f64,
    dashed: bool,
) {
    let &PlotSurface { cr, w, h, vp, ctx } = surf;
    cr.set_source_rgb(col.0, col.1, col.2);
    cr.set_line_width(lw);
    if dashed {
        cr.set_dash(&[6.0, 5.0], 0.0);
    } else {
        cr.set_dash(&[], 0.0);
    }
    let samples = (w as usize).clamp(320, 1200);
    let mut drawing = false;
    let mut prev_sy = 0.0_f64;
    for i in 0..=samples {
        let sx = (i as f64) / (samples as f64) * w;
        let (x, _) = vp.screen_to_world(sx, 0.0, w, h);
        if let Some(y) = eval_x(expr, ctx, x) {
            let (_, sy) = vp.world_to_screen(x, y, w, h);
            if y.is_finite() && sy.abs() < h * 5.0 {
                if drawing && (sy - prev_sy).abs() < h * 0.95 {
                    cr.line_to(sx, sy);
                } else {
                    if drawing {
                        let _ = cr.stroke();
                    }
                    cr.move_to(sx, sy);
                    drawing = true;
                }
                prev_sy = sy;
            } else if drawing {
                let _ = cr.stroke();
                drawing = false;
            }
        } else if drawing {
            let _ = cr.stroke();
            drawing = false;
        }
    }
    if drawing {
        let _ = cr.stroke();
    }
    cr.set_dash(&[], 0.0);
}

fn draw_explicit_x(surf: &PlotSurface<'_>, expr: &Expr, col: (f64, f64, f64)) {
    let &PlotSurface { cr, w, h, vp, ctx } = surf;
    cr.set_source_rgb(col.0, col.1, col.2);
    cr.set_line_width(2.4);
    let samples = (h as usize).clamp(240, 800);
    let mut drawing = false;
    for i in 0..=samples {
        let sy = (i as f64) / (samples as f64) * h;
        let (_, y) = vp.screen_to_world(0.0, sy, w, h);
        if let Some(x) = eval_var(expr, ctx, "y", y) {
            let (sx, _) = vp.world_to_screen(x, y, w, h);
            if sx.is_finite() && sx.abs() < w * 4.0 {
                if drawing {
                    cr.line_to(sx, sy);
                } else {
                    cr.move_to(sx, sy);
                    drawing = true;
                }
            } else if drawing {
                let _ = cr.stroke();
                drawing = false;
            }
        } else if drawing {
            let _ = cr.stroke();
            drawing = false;
        }
    }
    if drawing {
        let _ = cr.stroke();
    }
}

fn draw_polar(surf: &PlotSurface<'_>, expr: &Expr, col: (f64, f64, f64)) {
    let &PlotSurface { cr, w, h, vp, ctx } = surf;
    cr.set_source_rgb(col.0, col.1, col.2);
    cr.set_line_width(2.4);
    let t_max = if ctx.degrees { 360.0 } else { 2.0 * PI };
    let steps = 720usize;
    let mut drawing = false;
    for i in 0..=steps {
        let theta = (i as f64) / (steps as f64) * t_max;
        if let Some(r) = eval_var(expr, ctx, "theta", theta) {
            let rad = if ctx.degrees { theta.to_radians() } else { theta };
            let (sx, sy) = vp.world_to_screen(r * rad.cos(), r * rad.sin(), w, h);
            if drawing {
                cr.line_to(sx, sy);
            } else {
                cr.move_to(sx, sy);
                drawing = true;
            }
        } else if drawing {
            let _ = cr.stroke();
            drawing = false;
        }
    }
    if drawing {
        let _ = cr.stroke();
    }
}

fn draw_parametric(
    surf: &PlotSurface<'_>,
    x_expr: &Expr,
    y_expr: &Expr,
    t_min: f64,
    t_max: f64,
    col: (f64, f64, f64),
) {
    let &PlotSurface { cr, w, h, vp, ctx } = surf;
    cr.set_source_rgb(col.0, col.1, col.2);
    cr.set_line_width(2.4);
    let steps = 400usize;
    let mut drawing = false;
    for i in 0..=steps {
        let t = t_min + (i as f64) / (steps as f64) * (t_max - t_min);
        if let (Some(x), Some(y)) = (eval_var(x_expr, ctx, "t", t), eval_var(y_expr, ctx, "t", t)) {
            let (sx, sy) = vp.world_to_screen(x, y, w, h);
            if drawing {
                cr.line_to(sx, sy);
            } else {
                cr.move_to(sx, sy);
                drawing = true;
            }
        } else if drawing {
            let _ = cr.stroke();
            drawing = false;
        }
    }
    if drawing {
        let _ = cr.stroke();
    }
}

fn draw_inequality_shade(
    surf: &PlotSurface<'_>,
    lhs: &Expr,
    rhs: &Expr,
    op: IneqOp,
    col: (f64, f64, f64),
) {
    let &PlotSurface { cr, w, h, vp, ctx } = surf;
    cr.set_source_rgba(col.0, col.1, col.2, 0.22);
    let cols = 72usize;
    let rows = 48usize;
    let cw = w / cols as f64;
    let ch = h / rows as f64;
    for r in 0..rows {
        let sy = (r as f64 + 0.5) * ch;
        for c in 0..cols {
            let sx = (c as f64 + 0.5) * cw;
            let (x, y) = vp.screen_to_world(sx, sy, w, h);
            if let (Some(lv), Some(rv)) = (eval_xy(lhs, ctx, x, y), eval_xy(rhs, ctx, x, y)) {
                let d = lv - rv;
                let ok = match op {
                    IneqOp::Lt => d < 0.0,
                    IneqOp::Le => d <= 0.0,
                    IneqOp::Gt => d > 0.0,
                    IneqOp::Ge => d >= 0.0,
                };
                if ok {
                    cr.rectangle(c as f64 * cw, r as f64 * ch, cw + 0.5, ch + 0.5);
                }
            }
        }
    }
    let _ = cr.fill();
}

/// Marching Squares contour renderer for implicit equations (`x^2 + y^2 = 9`, `2x + y = 3`).
fn draw_implicit(
    surf: &PlotSurface<'_>,
    lhs: &Expr,
    rhs: &Expr,
    col: (f64, f64, f64),
    dashed: bool,
) {
    let &PlotSurface { cr, w, h, vp, ctx } = surf;
    cr.set_source_rgb(col.0, col.1, col.2);
    cr.set_line_width(2.3);
    if dashed {
        cr.set_dash(&[6.0, 5.0], 0.0);
    } else {
        cr.set_dash(&[], 0.0);
    }

    let nx = 84usize;
    let ny = 60usize;
    let mut grid = vec![vec![0.0_f64; nx + 1]; ny + 1];
    for (r, row) in grid.iter_mut().enumerate() {
        let sy = (r as f64) / (ny as f64) * h;
        for (c, cell) in row.iter_mut().enumerate() {
            let sx = (c as f64) / (nx as f64) * w;
            let (x, y) = vp.screen_to_world(sx, sy, w, h);
            *cell = eval_xy(lhs, ctx, x, y)
                .and_then(|l| Some(l - eval_xy(rhs, ctx, x, y)?))
                .unwrap_or(f64::NAN);
        }
    }

    let interp = |v0: f64, v1: f64| -> f64 {
        let d = v1 - v0;
        if d.abs() < 1e-12 { 0.5 } else { (-v0 / d).clamp(0.0, 1.0) }
    };

    let cw = w / nx as f64;
    let ch = h / ny as f64;
    for r in 0..ny {
        for c in 0..nx {
            let v0 = grid[r][c];
            let v1 = grid[r][c + 1];
            let v2 = grid[r + 1][c + 1];
            let v3 = grid[r + 1][c];
            if !v0.is_finite() || !v1.is_finite() || !v2.is_finite() || !v3.is_finite() {
                continue;
            }
            let x0 = c as f64 * cw;
            let y0 = r as f64 * ch;
            let mut pts = Vec::with_capacity(4);
            if v0 * v1 <= 0.0 {
                pts.push((x0 + interp(v0, v1) * cw, y0));
            }
            if v1 * v2 <= 0.0 {
                pts.push((x0 + cw, y0 + interp(v1, v2) * ch));
            }
            if v2 * v3 <= 0.0 {
                pts.push((x0 + interp(v3, v2) * cw, y0 + ch));
            }
            if v3 * v0 <= 0.0 {
                pts.push((x0, y0 + interp(v0, v3) * ch));
            }
            if pts.len() >= 2 {
                cr.move_to(pts[0].0, pts[0].1);
                cr.line_to(pts[1].0, pts[1].1);
                if pts.len() == 4 {
                    cr.move_to(pts[2].0, pts[2].1);
                    cr.line_to(pts[3].0, pts[3].1);
                }
            }
        }
    }
    let _ = cr.stroke();
    cr.set_dash(&[], 0.0);
}

pub fn export_graph_png(
    path: &Path,
    width: i32,
    height: i32,
    vp: Viewport,
    eval: &GraphEvaluation,
    table: &TableData,
    opts: GraphRenderOptions,
) -> Result<(), String> {
    let surface = ImageSurface::create(Format::ARgb32, width, height)
        .map_err(|e| format!("PNG yüzeyi oluşturulamadı: {e}"))?;
    {
        let cr = Context::new(&surface).map_err(|e| e.to_string())?;
        render_graph_to_cairo(
            &cr,
            width as f64,
            height as f64,
            vp,
            eval,
            table,
            GraphRenderOptions {
                selected_poi: None,
                ..opts
            },
        );
    }
    let mut file = File::create(path).map_err(|e| format!("Dosya oluşturulamadı: {e}"))?;
    surface
        .write_to_png(&mut file)
        .map_err(|e| format!("PNG yazılamadı: {e}"))
}
