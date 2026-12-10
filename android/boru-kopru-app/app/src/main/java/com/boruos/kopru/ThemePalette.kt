package com.boruos.kopru

import android.content.Context
import android.graphics.Color
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.util.TypedValue
import android.widget.Button
import android.widget.LinearLayout

data class BoruPalette(
    val isDark: Boolean,
    val canvas: Int,
    val surface: Int,
    val border: Int,
    val text: Int,
    val muted: Int,
    val accent: Int,
    val accentContrast: Int,
    val ok: Int,
    val warn: Int,
    val danger: Int,
    val info: Int,
)

object ThemePalette {
    val Light = BoruPalette(
        isDark = false,
        canvas = Color.parseColor("#F2E6D8"),
        surface = Color.parseColor("#FAF4EC"),
        border = Color.parseColor("#E5D5C3"),
        text = Color.parseColor("#2B3033"),
        muted = Color.parseColor("#636B70"),
        accent = Color.parseColor("#2B3033"),
        accentContrast = Color.parseColor("#FAF4EC"),
        ok = Color.parseColor("#2E5E4E"),
        warn = Color.parseColor("#8C5A2B"),
        danger = Color.parseColor("#8F342E"),
        info = Color.parseColor("#35536B"),
    )

    val Dark = BoruPalette(
        isDark = true,
        canvas = Color.parseColor("#2B3033"),
        surface = Color.parseColor("#383E42"),
        border = Color.parseColor("#4A5156"),
        text = Color.parseColor("#F2E6D8"),
        muted = Color.parseColor("#BDB3A7"),
        accent = Color.parseColor("#F2E6D8"),
        accentContrast = Color.parseColor("#2B3033"),
        ok = Color.parseColor("#7FB39E"),
        warn = Color.parseColor("#D9A76A"),
        danger = Color.parseColor("#D97A73"),
        info = Color.parseColor("#88AEC7"),
    )

    val CTRL_MIN = Color.parseColor("#5E8B7E")
    val CTRL_MAX = Color.parseColor("#D49B35")
    val CTRL_CLOSE = Color.parseColor("#C84B31")

    fun dp(ctx: Context, v: Int): Int {
        return TypedValue.applyDimension(
            TypedValue.COMPLEX_UNIT_DIP,
            v.toFloat(),
            ctx.resources.displayMetrics
        ).toInt()
    }

    fun makeFlatBox(
        ctx: Context,
        bgColor: Int,
        borderColor: Int,
        radiusDp: Int = 4,
        strokeDp: Int = 1,
    ): GradientDrawable {
        return GradientDrawable().apply {
            shape = GradientDrawable.RECTANGLE
            setColor(bgColor)
            setStroke(dp(ctx, strokeDp), borderColor)
            cornerRadius = dp(ctx, radiusDp).toFloat()
        }
    }

    fun makeCircle(color: Int): GradientDrawable {
        return GradientDrawable().apply {
            shape = GradientDrawable.OVAL
            setColor(color)
        }
    }

    fun styleFlatButton(
        btn: Button,
        ctx: Context,
        pal: BoruPalette,
        variant: String = "default",
    ) {
        val bg: Int
        val fg: Int
        val brd: Int
        when (variant) {
            "primary" -> {
                bg = pal.accent
                fg = pal.accentContrast
                brd = pal.accent
            }
            "ok" -> {
                bg = pal.surface
                fg = pal.ok
                brd = pal.ok
            }
            "warn" -> {
                bg = pal.surface
                fg = pal.warn
                brd = pal.warn
            }
            "danger" -> {
                bg = pal.surface
                fg = pal.danger
                brd = pal.danger
            }
            else -> {
                bg = pal.surface
                fg = pal.text
                brd = pal.border
            }
        }
        btn.background = makeFlatBox(ctx, bg, brd, 4, 1)
        btn.setTextColor(fg)
        btn.isAllCaps = false
        btn.typeface = Typeface.create("sans-serif", Typeface.BOLD)
        btn.textSize = 13f
        btn.elevation = 0f
        btn.stateListAnimator = null
        btn.setPadding(dp(ctx, 12), dp(ctx, 8), dp(ctx, 12), dp(ctx, 8))
    }

    fun makeCard(ctx: Context, pal: BoruPalette): LinearLayout {
        return LinearLayout(ctx).apply {
            orientation = LinearLayout.VERTICAL
            background = makeFlatBox(ctx, pal.surface, pal.border, 4, 1)
            elevation = 0f
            val p = dp(ctx, 12)
            setPadding(p, p, p, p)
        }
    }
}
