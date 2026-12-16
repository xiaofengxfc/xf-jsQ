package com.xiaofengxfc.xfaccelerator

import org.junit.Assert.assertEquals
import org.junit.Test

class NodeNameTest {
    @Test
    fun reservedGroupNamesAreRenamedLikeDesktop() {
        val used = mutableSetOf("AUTO", "GAME")
        assertEquals("AUTO #2", reserveNodeName("AUTO", used))
        assertEquals("GAME #2", reserveNodeName("GAME", used))
        assertEquals("AUTO #3", reserveNodeName("AUTO", used))
    }

    @Test
    fun duplicateNamesGetStableSuffixes() {
        val used = mutableSetOf("AUTO", "GAME")
        assertEquals("香港 01", reserveNodeName("香港 01", used))
        assertEquals("香港 01 #2", reserveNodeName("香港 01", used))
        assertEquals("香港 01 #3", reserveNodeName("香港 01", used))
    }
}
