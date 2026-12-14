package com.example.notitia.ui.components

import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.withStyle
import com.example.notitia.ui.theme.NotitiaTheme

private const val SEPARATOR = " · "

// Screen readers would read the middle dot aloud, so they get commas instead.
private const val SPOKEN_SEPARATOR = ", "

// What a screen reader says for parts shown side by side: a short pause between each.
fun spokenList(parts: List<String>): String = parts.joinToString(SPOKEN_SEPARATOR)

// "14:02 · 42 min · 4 participants": secondary details, with fixed-width digits so they line up.
// alert comes after, in red: something late ("2 en retard"), and attention last, in amber: something to look at
// ("À vérifier"). Their words say it too.
@Composable
fun DetailsLine(
    parts: List<String>,
    modifier: Modifier = Modifier,
    style: TextStyle = NotitiaTheme.typography.timestamp,
    alert: String? = null,
    attention: String? = null,
    color: Color = NotitiaTheme.colors.textSecondary,
) {
    val colors = NotitiaTheme.colors
    val marked = listOfNotNull(
        alert?.let { it to SpanStyle(color = colors.red, fontWeight = FontWeight.SemiBold) },
        attention?.let { it to SpanStyle(color = colors.amber, fontWeight = FontWeight.SemiBold) },
    )
    val all = parts + marked.map { it.first }
    Text(
        text = buildAnnotatedString {
            append(parts.joinToString(SEPARATOR))
            marked.forEachIndexed { index, (words, markStyle) ->
                if (parts.isNotEmpty() || index > 0) append(SEPARATOR)
                withStyle(markStyle) { append(words) }
            }
        },
        style = style,
        color = color,
        modifier = modifier.semantics { contentDescription = spokenList(all) },
    )
}
