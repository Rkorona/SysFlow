package io.sysflow.feature.app

import android.content.Context
import io.sysflow.core.ui.components.StatusTone
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.jsonPrimitive

enum class UadRemoval(val label: String, val tone: StatusTone) {
    Recommended("推荐精简", StatusTone.Positive),
    Advanced("进阶精简", StatusTone.Info),
    Expert("专家谨慎", StatusTone.Warning),
    Unsafe("危险勿动", StatusTone.Error);

    companion object {
        fun parse(raw: String?): UadRemoval = when (raw?.lowercase()) {
            "recommended" -> Recommended
            "advanced" -> Advanced
            "expert" -> Expert
            else -> Unsafe
        }
    }
}

data class UadEntry(
    val packageName: String,
    val list: String,
    val description: String,
    val removal: UadRemoval,
    val dependencies: List<String> = emptyList(),
    val neededBy: List<String> = emptyList(),
)

/**
 * Offline Universal Android Debloater (UAD Next-Gen) package safety knowledge base.
 */
class UadDatabase(private val context: Context) {

    private val loadMutex = Mutex()

    @Volatile
    private var entries: Map<String, UadEntry>? = null

    suspend fun lookup(packageName: String): UadEntry? {
        val map = ensureLoaded()
        return map[packageName]
    }

    suspend fun lookupAll(packages: Collection<String>): Map<String, UadEntry> {
        val map = ensureLoaded()
        if (map.isEmpty() || packages.isEmpty()) return emptyMap()
        val out = HashMap<String, UadEntry>(packages.size)
        for (pkg in packages) {
            map[pkg]?.let { out[pkg] = it }
        }
        return out
    }

    internal suspend fun ensureLoaded(): Map<String, UadEntry> {
        entries?.let { return it }
        return loadMutex.withLock {
            entries?.let { return@withLock it }
            val loaded = withContext(Dispatchers.IO) {
                runCatching {
                    context.assets.open(ASSET_NAME).bufferedReader().use { reader ->
                        parseUadJson(reader.readText())
                    }
                }.getOrDefault(emptyMap())
            }
            entries = loaded
            loaded
        }
    }

    companion object {
        private const val ASSET_NAME = "uad_lists.json"

        internal fun parseUadJson(text: String): Map<String, UadEntry> {
            val root = Json.parseToJsonElement(text) as? JsonObject ?: return emptyMap()
            val out = HashMap<String, UadEntry>(root.size)
            for ((pkg, value) in root) {
                val obj = value as? JsonObject ?: continue
                val removal = UadRemoval.parse(obj["removal"]?.jsonPrimitive?.contentOrNull)
                val list = obj["list"]?.jsonPrimitive?.contentOrNull ?: "Unknown"
                val description = obj["description"]?.jsonPrimitive?.contentOrNull.orEmpty()
                val deps = (obj["dependencies"] as? JsonArray).orEmpty()
                    .mapNotNull { (it as? JsonPrimitive)?.contentOrNull }
                val neededBy = (obj["neededBy"] as? JsonArray).orEmpty()
                    .mapNotNull { (it as? JsonPrimitive)?.contentOrNull }
                out[pkg] = UadEntry(
                    packageName = pkg,
                    list = list,
                    description = description,
                    removal = removal,
                    dependencies = deps,
                    neededBy = neededBy,
                )
            }
            return out
        }
    }
}
