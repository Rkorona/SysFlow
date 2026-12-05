package io.sysflow.feature.app

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test

class AppModelsTest {
    private fun json(raw: String): JsonObject = Json.parseToJsonElement(raw).jsonObject

    @Test
    fun parsesAppListResultAndSizes() {
        val result = appListResult(
            json(
                """
                {
                  "cached": true,
                  "elapsed_ms": 12,
                  "truncated": false,
                  "packages": [
                    {
                      "package": "com.example.app",
                      "uid": 10123,
                      "user": 0,
                      "version_code": 42,
                      "apk_kb": 20480,
                      "system": false,
                      "disabled": true
                    }
                  ]
                }
                """.trimIndent(),
            ),
        )
        assertTrue(result.cached)
        assertEquals(1, result.packages.size)
        assertEquals("com.example.app", result.packages[0].packageName)
        assertTrue(result.packages[0].disabled)
        assertEquals("20.0 MB", formatAppSizeInline(result.packages[0].apkKb))
    }

    @Test
    fun parsesAppDetailWithProtectionAndPermissions() {
        val detail = appDetail(
            json(
                """
                {
                  "package": "com.example.app",
                  "uid": 10123,
                  "version": "1.2.3",
                  "version_code": 123,
                  "target_sdk": 35,
                  "min_sdk": 24,
                  "apk_kb": 10240,
                  "data_kb": 2048,
                  "system": false,
                  "disabled": false,
                  "hidden": true,
                  "protection": { "protected": true, "reason": "current launcher", "needs_force": true },
                  "permissions": {
                    "granted": ["android.permission.CAMERA"],
                    "denied": ["android.permission.READ_SMS"],
                    "requested": ["android.permission.CAMERA", "android.permission.READ_SMS"]
                  }
                }
                """.trimIndent(),
            ),
        )
        assertNotNull(detail)
        assertTrue(detail!!.hidden)
        assertFalse(detail.disabled)
        assertTrue(detail.protection.protected)
        assertTrue(detail.protection.needsForce)
        assertEquals("当前默认桌面（需强制确认）", protectionReasonLabel(detail.protection.reason))
        assertEquals(listOf("android.permission.CAMERA"), detail.grantedPermissions)
    }
}
