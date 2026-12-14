import java.time.LocalDate
import java.time.ZoneOffset
import java.time.format.DateTimeFormatter

fun androidVersionCode(releaseCode: String?): Int {
    if (releaseCode == null) {
        // Keep the nightly yyyyMMdd00 scheme in a consistent time zone.
        val date = LocalDate.now(ZoneOffset.UTC).format(DateTimeFormatter.BASIC_ISO_DATE)
        return (date + "00").toInt()
    }

    return requireNotNull(releaseCode.toIntOrNull()?.takeIf { it > 0 }) {
        "BLANCHE_ANDROID_VERSION_CODE must be a positive 32-bit integer."
    }
}
