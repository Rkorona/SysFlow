package io.sysflow.feature.home

import io.sysflow.core.model.CapsData
import io.sysflow.core.model.SnapshotData
import io.sysflow.feature.storage.parseStorageSnapshot
import io.sysflow.feature.tweaks.SystemTweaksState
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.intOrNull
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive

enum class HealthTarget {
    Tweaks,
    Network,
    Storage,
    Wakelock,
}

data class HealthRecommendation(
    val id: String,
    val title: String,
    val description: String,
    val pointsGain: Int,
    val target: HealthTarget,
)

data class SystemHealthReport(
    val score: Int,
    val grade: String,
    val recommendations: List<HealthRecommendation>,
)

/**
 * Computes a 0..100 device optimization & hygiene score from live SysFlow module snapshots and
 * framework tuning state, generating actionable one-tap recommendations.
 */
object SystemHealthEngine {

    fun evaluate(
        snapshot: SnapshotData,
        caps: CapsData,
        tweaks: SystemTweaksState?,
    ): SystemHealthReport {
        var score = 0
        val recommendations = mutableListOf<HealthRecommendation>()

        // 1. Framework & Freezer (max 35 pts)
        if (tweaks?.appFreezerEnabled != false) {
            score += 15
        } else {
            recommendations += HealthRecommendation(
                id = "freezer",
                title = "启用系统应用缓存冻结",
                description = "开启 cgroup 冻结以降低后台待机功耗",
                pointsGain = 15,
                target = HealthTarget.Tweaks,
            )
        }

        if (tweaks?.phantomBypassed == true) {
            score += 10
        } else {
            recommendations += HealthRecommendation(
                id = "phantom",
                title = "解除 Phantom 进程限制",
                description = "防止系统误杀多子进程后台工具",
                pointsGain = 10,
                target = HealthTarget.Tweaks,
            )
        }

        if ((tweaks?.animationScale ?: 1.0f) <= 0.5f) {
            score += 10
        } else {
            recommendations += HealthRecommendation(
                id = "anim",
                title = "加速系统窗口动画",
                description = "将动画缩放调至 0.5x 或 0.25x 提升响应速度",
                pointsGain = 10,
                target = HealthTarget.Tweaks,
            )
        }

        // 2. Network & Private DNS (max 25 pts)
        val netMod = snapshot.modules["network"]?.jsonObject
        val dnsMode = netMod?.get("network.dns.mode")?.jsonPrimitive?.contentOrNull
        if (dnsMode == "hostname" || dnsMode == "opportunistic") {
            score += 25
        } else {
            score += 10
            if (caps.modules["network"]?.supported == true) {
                recommendations += HealthRecommendation(
                    id = "dns",
                    title = "配置加密 Private DNS",
                    description = "使用 DoT 拦截广告与追踪并加密解析",
                    pointsGain = 15,
                    target = HealthTarget.Network,
                )
            }
        }

        // 3. Storage headroom (max 20 pts)
        val storage = parseStorageSnapshot(snapshot.modules["storage"])
        val usedPct = storage?.capacity?.usedPct ?: 0
        if (usedPct < 85) {
            score += 20
        } else {
            score += 5
            recommendations += HealthRecommendation(
                id = "storage",
                title = "存储空间已用 $usedPct%",
                description = "建议检查大目录占用或执行缓存清理",
                pointsGain = 15,
                target = HealthTarget.Storage,
            )
        }

        // 4. Wakelock & Power hygiene (max 20 pts)
        val wakeMod = snapshot.modules["wakelock"]?.jsonObject
        val activeSources = wakeMod?.get("wakelock.active_count")?.jsonPrimitive?.intOrNull ?: 0
        if (activeSources <= 3) {
            score += 20
        } else {
            score += 10
            recommendations += HealthRecommendation(
                id = "wakelock",
                title = "存在多个活跃唤醒源",
                description = "检查并限制高耗电应用的 WakeLock",
                pointsGain = 10,
                target = HealthTarget.Wakelock,
            )
        }

        val clamped = score.coerceIn(0, 100)
        val grade = when {
            clamped >= 85 -> "优秀"
            clamped >= 65 -> "良好"
            else -> "待优化"
        }
        return SystemHealthReport(
            score = clamped,
            grade = grade,
            recommendations = recommendations.sortedByDescending { it.pointsGain }.take(3),
        )
    }
}
