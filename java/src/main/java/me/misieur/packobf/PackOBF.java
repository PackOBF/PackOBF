package me.misieur.packobf;

import me.misieur.packobf.annotations.NotNull;
import me.misieur.packobf.annotations.Nullable;
import me.misieur.packobf.log.LogCallback;
import me.misieur.packobf.log.LogLevel;
import me.misieur.packobf.options.MinecraftVersion;
import me.misieur.packobf.options.Options;
import me.misieur.packobf.progress.*;

import java.io.IOException;
import java.nio.file.Path;

/**
 * A safe way to use PackOBF through Java
 */
@SuppressWarnings("OptionalAssignedToNull")
public class PackOBF {

    /**
     * Optimizes a resource pack using the Rust PackOBF library through Java
     *
     * @param input The bytes of your Minecraft: Java Edition resource pack (must be a conventional ZIP)
     * @param options The options that PackOBF will use to optimize the resource pack
     * @param logCallback A function called by the Rust library to print logs
     * @param progressCallback A function called by the Rust library to give the current progress
     * @param cacheFile The path to a file that PackOBF will use to cache compressed files (`.bin` extension is recommended)
     *
     * @return The bytes of the optimized resource pack as ZIP file (may not respect ZIP conventions)
     * @throws IOException If the library had an important error, that forced it to stop precessing the resource pack.
     */
    public static byte[] optimizeZip(
            @NotNull byte[] input,
            @NotNull Options options,
            @NotNull LogCallback logCallback,
            @NotNull ProgressCallback progressCallback,
            @Nullable Path cacheFile
    ) throws IOException {
        // Check arguments
        if (input == null) throw new IllegalArgumentException("Input ZIP is null");
        if (input.length == 0) throw new IllegalArgumentException("Input ZIP is empty");
        if (options == null) throw new IllegalArgumentException("Options are null");
        if (options.compression() == null) throw new IllegalArgumentException("Compression is null");
        if (options.soundQuality() == null) throw new IllegalArgumentException("Sound quality is null");
        if (options.shaderCompression() == null) throw new IllegalArgumentException("Shader compression is null");
        if (options.numThreads() == null) throw new IllegalArgumentException("Number of threads is null");
        if (options.targetVersion() == null) throw new IllegalArgumentException("Target version is null");
        if (logCallback == null) throw new IllegalArgumentException("Log callback is null");
        if (progressCallback == null) throw new IllegalArgumentException("Progress callback is null");

        // Call native library through me.misieur.packobf.Native#optimizeZip
        Native.load();
        return Native.optimizeZip(
                input,
                new Native.Options(
                        options.compression().value(),
                        options.shaderCompression().value(),
                        options.soundQuality().value(),
                        options.renameFiles(),
                        options.blockUnzipping(),
                        options.corruptPngFiles(),
                        options.rawJson(),
                        options.keepUnknownFields(),
                        options.numThreads().orElse(0),
                        options.targetVersion().map(MinecraftVersion::id).orElse(0)
                ),
                (level, message) -> {
                    LogLevel logLevel;
                    if (level == 0) {
                        logLevel = LogLevel.INFO;
                    } else if (level == 1) {
                        logLevel = LogLevel.WARNING;
                    } else {
                        logLevel = LogLevel.ERROR;
                    }
                    logCallback.onLog(logLevel, message);
                },
                (state, current, total, currentString) -> {
                    if (state == 0) {
                        progressCallback.onProgress(new IdleProgress());
                    } else if (state == 1) {
                        progressCallback.onProgress(new ReadingZipProgress(current, total));
                    } else if (state == 2) {
                        progressCallback.onProgress(new ParsingProgress(currentString));
                    } else if (state == 3) {
                        progressCallback.onProgress(new FinishingProgress());
                    } else if (state == 4) {
                        progressCallback.onProgress(new DoneProgress());
                    }
                },
                cacheFile != null ? cacheFile.toAbsolutePath().toString() : null
        );
    }

}
