package com.yizhuan.mobile.state

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class SourceInputTest {
    @Test
    fun detectsJsonWithWhitespaceAndBom() {
        assertTrue(isSourceJsonInput("""{"schema":1}"""))
        assertTrue(isSourceJsonInput("  \n\uFEFF  {\"schema\":1}"))
    }

    @Test
    fun treatsUrlsAndPlainTextAsNonJson() {
        assertFalse(isSourceJsonInput("https://example.com/source.json"))
        assertFalse(isSourceJsonInput("not a url"))
    }
}
