package com.boruos.kopru

import android.content.Context
import android.graphics.Color
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.text.TextUtils
import android.util.TypedValue
import android.view.View
import android.widget.Button
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.LinearLayout

data class BoruPalette(
    val isDark: Boolean,
    val canvas: Int,
    val surface: Int,
    val inputBg: Int,
    val text: Int,
    val muted: Int,
    val hint: Int,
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
        inputBg = Color.parseColor("#E8DAC9"),
        text = Color.parseColor("#2B3033"),
        muted = Color.parseColor("#5C6368"),
        hint = Color.parseColor("#6E6862"),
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
        inputBg = Color.parseColor("#31373B"),
        text = Color.parseColor("#F2E6D8"),
        muted = Color.parseColor("#BDB3A7"),
        hint = Color.parseColor("#9E968D"),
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
        radiusDp: Int = 16,
    ): GradientDrawable {
        return GradientDrawable().apply {
            shape = GradientDrawable.RECTANGLE
            setColor(bgColor)
            cornerRadius = if (radiusDp >= 9999) 9999f else dp(ctx, radiusDp).toFloat()
        }
    }

    fun makeCircle(color: Int): GradientDrawable {
        return GradientDrawable().apply {
            shape = GradientDrawable.OVAL
            setColor(color)
        }
    }

    fun makeFloatingSheet(ctx: Context, pal: BoruPalette): LinearLayout {
        return LinearLayout(ctx).apply {
            orientation = LinearLayout.VERTICAL
            background = makeFlatBox(ctx, pal.surface, 20)
            elevation = 0f
            val p = dp(ctx, 16)
            setPadding(p, p, p, p)
        }
    }

    fun makeKnoblessProgressBar(ctx: Context, pal: BoruPalette, ratio: Float = 0.0f): FrameLayout {
        val clamped = ratio.coerceIn(0f, 1f)
        val track = FrameLayout(ctx).apply {
            layoutParams = LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.MATCH_PARENT,
                dp(ctx, 12)
            )
            background = makeFlatBox(ctx, pal.inputBg, 9999)
            elevation = 0f
        }
        val fill = View(ctx).apply {
            background = makeFlatBox(ctx, pal.accent, 9999)
            elevation = 0f
            tag = "fill:$clamped"
        }
        track.addView(fill, FrameLayout.LayoutParams(0, dp(ctx, 12)))
        track.post {
            val w = (track.width * clamped).toInt().coerceAtLeast(if (clamped > 0f) dp(ctx, 12) else 0)
            val lp = fill.layoutParams
            lp.width = w
            fill.layoutParams = lp
        }
        return track
    }

    fun styleFlatInput(
        edit: EditText,
        ctx: Context,
        pal: BoruPalette,
    ) {
        edit.background = makeFlatBox(ctx, pal.inputBg, 12)
        edit.setTextColor(pal.text)
        edit.setHintTextColor(pal.hint)
        edit.textSize = 14f
        edit.elevation = 0f
        edit.setPadding(dp(ctx, 12), dp(ctx, 10), dp(ctx, 12), dp(ctx, 10))
    }

    fun styleFlatButton(
        btn: Button,
        ctx: Context,
        pal: BoruPalette,
        variant: String = "default",
    ) {
        val bg: Int
        val fg: Int
        when (variant) {
            "primary" -> {
                bg = pal.accent
                fg = pal.accentContrast
            }
            "ok" -> {
                bg = pal.inputBg
                fg = pal.ok
            }
            "warn" -> {
                bg = pal.inputBg
                fg = pal.warn
            }
            "danger" -> {
                bg = pal.inputBg
                fg = pal.danger
            }
            "surface" -> {
                bg = pal.surface
                fg = pal.text
            }
            else -> {
                bg = pal.inputBg
                fg = pal.text
            }
        }
        btn.background = makeFlatBox(ctx, bg, 9999)
        btn.setTextColor(fg)
        btn.isAllCaps = false
        btn.maxLines = 1
        btn.ellipsize = TextUtils.TruncateAt.END
        btn.typeface = Typeface.create("sans-serif", Typeface.BOLD)
        btn.textSize = 12f
        btn.elevation = 0f
        btn.stateListAnimator = null
        btn.minWidth = 0
        btn.minimumWidth = 0
        btn.minHeight = dp(ctx, 36)
        btn.minimumHeight = dp(ctx, 36)
        btn.setPadding(dp(ctx, 12), dp(ctx, 6), dp(ctx, 12), dp(ctx, 6))
    }

    fun makeCard(ctx: Context, pal: BoruPalette): LinearLayout {
        return LinearLayout(ctx).apply {
            orientation = LinearLayout.VERTICAL
            background = makeFlatBox(ctx, pal.surface, 16)
            elevation = 0f
            val p = dp(ctx, 14)
            setPadding(p, p, p, p)
        }
    }
}
