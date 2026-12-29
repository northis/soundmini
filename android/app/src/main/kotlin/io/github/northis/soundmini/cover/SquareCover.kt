package io.github.northis.soundmini.cover

import android.content.Context
import android.util.AttributeSet
import android.widget.ImageView

/** The largest square that fits its place. */
class SquareCover(context: Context, attributes: AttributeSet) : ImageView(context, attributes) {
    override fun onMeasure(widthSpec: Int, heightSpec: Int) {
        val side = minOf(MeasureSpec.getSize(widthSpec), MeasureSpec.getSize(heightSpec))
        val spec = MeasureSpec.makeMeasureSpec(side, MeasureSpec.EXACTLY)
        super.onMeasure(spec, spec)
    }
}
