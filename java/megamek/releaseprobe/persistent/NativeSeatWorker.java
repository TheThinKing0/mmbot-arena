package megamek.releaseprobe.persistent;

import java.io.EOFException;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.nio.ByteBuffer;
import java.nio.CharBuffer;
import java.nio.charset.CharacterCodingException;
import java.nio.charset.CodingErrorAction;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.time.Duration;
import java.util.concurrent.ExecutionException;
import java.util.concurrent.FutureTask;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.TimeoutException;
import java.util.concurrent.atomic.AtomicBoolean;

/** One bot program kept running and asked one request at a time. */
public final class NativeSeatWorker implements AutoCloseable {
    public static final int MAX_REQUEST = 8_388_608;
    public static final int MAX_REPLY = 8_192;
    private final Process process;
    private final long timeoutNanos;
    private final AtomicBoolean busy = new AtomicBoolean();
    private final AtomicBoolean closed = new AtomicBoolean();

    private NativeSeatWorker(Process process, Duration timeout) {
        this.process = process;
        this.timeoutNanos = positiveNanos(timeout);
    }

    public static NativeSeatWorker start(Path executable, Path verifiedMtfDirectory, Path workingDirectory,
                                         Path stderrJournal, Duration timeout, int threads) throws IOException {
        positiveNanos(timeout);
        var exe = absolute(executable);
        var data = absolute(verifiedMtfDirectory);
        var cwd = absolute(workingDirectory);
        if (!Files.isRegularFile(exe) || !Files.isDirectory(data) || !Files.isDirectory(cwd)
                || !stderrJournal.isAbsolute() || !stderrJournal.getParent().toRealPath().startsWith(cwd)) {
            throw new IOException("worker requires verified absolute executable, MTF directory and private paths");
        }
        Files.createFile(stderrJournal);
        var builder = new ProcessBuilder(exe.toString(), data.toString(), "--serve")
                .directory(cwd.toFile()).redirectError(ProcessBuilder.Redirect.appendTo(stderrJournal.toFile()));
        megamek.client.bot.princess.KitCapabilities.configure(builder);
        builder.environment().put("BOT_THREADS", Integer.toString(threads));
        return new NativeSeatWorker(builder.start(), timeout);
    }

    // For tests with a stand-in process.
    static NativeSeatWorker detached(Process process, Duration timeout) {
        return new NativeSeatWorker(process, timeout);
    }

    private static Path absolute(Path path) throws IOException {
        if (!path.isAbsolute()) throw new IOException("relative worker path");
        return path.toRealPath();
    }

    private static long positiveNanos(Duration timeout) {
        long nanos = timeout.toNanos();
        if (nanos <= 0) throw new IllegalArgumentException("worker timeout must be positive");
        return nanos;
    }

    /** Returns the reply line with its line feed. The extras are empty or --phase and its value. */
    public String request(String state, String... extras) throws IOException {
        return requestUntil(System.nanoTime() + timeoutNanos, state, extras);
    }

    public String requestUntil(long deadline, String state, String... extras) throws IOException {
        if (deadline - System.nanoTime() <= 0) throw new IOException("worker request reached its hard timeout");
        if (closed.get()) throw new IOException("worker is closed");
        if (!busy.compareAndSet(false, true)) {
            close();
            throw new IOException("overlapping worker request");
        }
        FutureTask<String> task = null;
        try {
            if (!process.isAlive()) throw new IOException("worker exited before request");
            String header = phaseValue(extras);
            if ((long) header.length() + 1 + state.length() > MAX_REQUEST) {
                throw new IOException("worker request exceeded byte limit");
            }
            byte[] payload = utf8(state);
            byte[] phase = header.getBytes(StandardCharsets.US_ASCII);
            long length = (long) phase.length + 1 + payload.length;
            if (length > MAX_REQUEST) throw new IOException("worker request exceeded byte limit");
            task = new FutureTask<>(() -> {
                var stdin = process.getOutputStream();
                writeFrame(stdin, phase, payload, (int) length);
                return readReply(process.getInputStream());
            });
            Thread.startVirtualThread(task);
            return task.get(Math.min(timeoutNanos, deadline - System.nanoTime()), TimeUnit.NANOSECONDS);
        } catch (TimeoutException error) {
            close();
            throw new IOException("worker request reached its hard timeout", error);
        } catch (InterruptedException error) {
            close();
            Thread.currentThread().interrupt();
            throw new IOException("worker request interrupted", error);
        } catch (ExecutionException error) {
            close();
            throw new IOException("worker framing or I/O failed", error.getCause());
        } catch (IOException | RuntimeException error) {
            close();
            throw error;
        } finally {
            if (task != null && !task.isDone()) task.cancel(true);
            busy.set(false);
        }
    }

    private static String phaseValue(String[] extras) throws IOException {
        if (extras.length == 0) return "";
        if (extras.length != 2 || !"--phase".equals(extras[0]) || extras[1] == null
                || !extras[1].matches("[1-9][0-9]{0,18},[0-9]{1,10},[01],[01],[0-9]{1,10},[0-9]{1,10}")) {
            throw new IOException("unsupported worker request extras");
        }
        return extras[1];
    }

    private static byte[] utf8(String state) throws CharacterCodingException {
        ByteBuffer encoded = StandardCharsets.UTF_8.newEncoder().onMalformedInput(CodingErrorAction.REPORT)
                .onUnmappableCharacter(CodingErrorAction.REPORT).encode(CharBuffer.wrap(state));
        byte[] bytes = new byte[encoded.remaining()];
        encoded.get(bytes);
        return bytes;
    }

    private static void writeFrame(OutputStream out, byte[] phase, byte[] state, int length) throws IOException {
        out.write(Integer.toString(length).getBytes(StandardCharsets.US_ASCII));
        out.write('\n');
        out.write(phase);
        out.write('\n');
        out.write(state);
        out.flush();
    }

    private static String readReply(InputStream input) throws IOException {
        int length = 0;
        int digits = 0;
        for (int symbol = input.read(); symbol != '\n'; symbol = input.read()) {
            if (symbol < 0) throw new EOFException("worker reply length missing");
            int digit = symbol - '0';
            if (digit < 0 || digit > 9 || (digits > 0 && length == 0)
                    || length > (MAX_REPLY - digit) / 10) {
                throw new IOException("malformed or oversize worker reply length");
            }
            length = 10 * length + digit;
            digits++;
        }
        if (digits == 0 || length == 0) throw new IOException("worker reply has no line");
        byte[] body = input.readNBytes(length);
        if (body.length != length) throw new EOFException("truncated worker reply");
        if (body[body.length - 1] != '\n') throw new IOException("worker reply missing final LF");
        for (int index = 0; index < body.length - 1; ++index) {
            if (body[index] == '\n' || body[index] == '\r') throw new IOException("worker reply has more than one line");
        }
        return StandardCharsets.UTF_8.newDecoder().onMalformedInput(CodingErrorAction.REPORT)
                .onUnmappableCharacter(CodingErrorAction.REPORT).decode(ByteBuffer.wrap(body)).toString();
    }

    @Override
    public void close() {
        if (!closed.compareAndSet(false, true)) return;
        // Kill first: a blocked exchange may hold the pipe locks.
        if (process.isAlive()) process.destroyForcibly();
    }
}
