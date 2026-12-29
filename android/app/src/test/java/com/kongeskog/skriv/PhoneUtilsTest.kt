package com.kongeskog.skriv

import org.junit.Assert.assertEquals
import org.junit.Test

class PhoneUtilsTest {
    @Test
    fun normalizeFormatsUsAndInternationalNumbers() {
        assertEquals("+15551234567", PhoneUtils.normalize("(555) 123-4567"))
        assertEquals("+48123456789", PhoneUtils.normalize("+48 123-456-789"))
        assertEquals("5551234567", PhoneUtils.last10("+15551234567"))
    }
}
