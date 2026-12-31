package megamek.client.bot.princess;

import java.io.IOException;
import java.net.URI;
import java.net.http.HttpClient;
import java.net.http.HttpRequest;
import java.net.http.HttpResponse;
import java.nio.file.Files;
import java.nio.file.Path;
import java.security.MessageDigest;
import java.security.NoSuchAlgorithmException;
import java.time.Duration;
import java.util.HexFormat;

/** Sends a Game Log ZIP. {@code -Dmegamek.gamelog.uploadUrl} sets another HTTPS address, or {@code off}. */
public final class GameLogUploader {
    public static final String DEFAULT_UPLOAD_URL = "https://logs.nubattlevalue.com/api/gamelog";
    public static final String UPLOAD_URL_PROPERTY = "megamek.gamelog.uploadUrl";
    public static final long MAX_UPLOAD_BYTES = 512L * 1024L;
    static final long MAX_EXPANDED_BYTES = 5L * 1024 * 1024;

    static boolean tooLarge(Path file) throws IOException {
        if (Files.size(file) > MAX_UPLOAD_BYTES) return true;
        try (var zip = new java.util.zip.ZipFile(file.toFile())) {
            long left = MAX_EXPANDED_BYTES;
            var entries = zip.entries();
            while (entries.hasMoreElements()) {
                long size = entries.nextElement().getSize();
                if (size < 0 || size > left) return true;
                left -= size;
            }
            return false;
        }
    }

    private static final Duration TIMEOUT = Duration.ofSeconds(15);

    public record UploadResult(boolean ok, int statusCode, String sha256, String message) {}

    private GameLogUploader() {}

    public static boolean isConfigured() {
        return configuredUri() != null;
    }

    public static String configuredEndpoint() {
        URI uri = configuredUri();
        return (uri != null) ? uri.toString() : "";
    }

    private static URI configuredUri() {
        String raw = System.getProperty(UPLOAD_URL_PROPERTY, "").trim();
        if (raw.isEmpty()) {
            raw = DEFAULT_UPLOAD_URL;
        }
        if ("off".equalsIgnoreCase(raw) || "none".equalsIgnoreCase(raw)) {
            return null;
        }
        try {
            URI uri = URI.create(raw);
            if (!"https".equalsIgnoreCase(uri.getScheme())) {
                return null;
            }
            String host = uri.getHost();
            if (host == null || host.isBlank()) {
                return null;
            }
            return uri;
        } catch (IllegalArgumentException invalid) {
            return null;
        }
    }

    public static UploadResult upload(Path zipFile) throws IOException, InterruptedException {
        return upload(zipFile, "");
    }

    public static UploadResult upload(Path zipFile, String anonPlayerId) throws IOException, InterruptedException {
        URI endpoint = configuredUri();
        if (endpoint == null) {
            return new UploadResult(false, 0, "", "Upload endpoint is not configured.");
        }
        if (zipFile == null || !Files.isRegularFile(zipFile)) {
            throw new IOException("Game log ZIP file does not exist.");
        }
        long size = Files.size(zipFile);
        if (size <= 0L || tooLarge(zipFile)) {
            throw new IOException("Game log ZIP exceeds the 512 KB upload limit (" + size + " bytes).");
        }
        byte[] payload = Files.readAllBytes(zipFile);
        String digest = sha256Hex(payload);

        HttpClient client = HttpClient.newBuilder()
                .connectTimeout(TIMEOUT)
                .build();
        HttpRequest.Builder req = HttpRequest.newBuilder(endpoint)
                .timeout(TIMEOUT)
                .header("Content-Type", "application/zip")
                .header("X-Client-Version", GameLogCapture.clientVersion())
                .header("X-Content-SHA256", digest);
        if (anonPlayerId != null && !anonPlayerId.isBlank()) {
            req.header("X-Anonymous-Id", anonPlayerId.trim());
        }
        HttpRequest request = req.POST(HttpRequest.BodyPublishers.ofByteArray(payload)).build();
        HttpResponse<String> response = client.send(request, HttpResponse.BodyHandlers.ofString());
        int code = response.statusCode();
        boolean ok = code >= 200 && code < 300;
        return new UploadResult(ok, code, digest, ok ? "Uploaded" : ("HTTP " + code));
    }

    private static String sha256Hex(byte[] bytes) {
        try {
            return HexFormat.of().formatHex(MessageDigest.getInstance("SHA-256").digest(bytes));
        } catch (NoSuchAlgorithmException impossible) {
            throw new IllegalStateException("SHA-256 unavailable", impossible);
        }
    }
}
