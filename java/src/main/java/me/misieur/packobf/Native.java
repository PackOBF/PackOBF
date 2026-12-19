package me.misieur.packobf;

import me.misieur.packobf.annotations.Nullable;

import java.io.IOException;
import java.nio.file.*;
import java.util.Locale;

public class Native {

    private Native() {
    }

    static class Options {

        Options(int compression, int shaderCompression, int soundQuality, boolean renameFiles, boolean blockUnzipping, boolean corruptPngFiles, boolean rawJson, boolean keepUnknownFields, int numThreads, int targetVersion) {
            this.compression = compression;
            this.shaderCompression = shaderCompression;
            this.soundQuality = soundQuality;
            this.renameFiles = renameFiles;
            this.blockUnzipping = blockUnzipping;
            this.corruptPngFiles = corruptPngFiles;
            this.rawJson = rawJson;
            this.keepUnknownFields = keepUnknownFields;
            this.numThreads = numThreads;
            this.targetVersion = targetVersion;
        }

        int compression;
        int shaderCompression;
        int soundQuality;
        boolean renameFiles;
        boolean blockUnzipping;
        boolean corruptPngFiles;
        boolean rawJson;
        boolean keepUnknownFields;
        int numThreads;
        int targetVersion;
    }

    interface LogCallback {
        void onLog(int level, String message);
    }

    interface ProgressCallback {
        void onProgress(int state, int current, int total, @Nullable String currentString);
    }

    private static volatile boolean enabled = false;

    static native byte[] optimizeZip(
            byte[] input,
            Options options,
            LogCallback logCallback,
            ProgressCallback progressCallback,
            String cacheFile
    ) throws IOException;

    static void load() throws IOException {
        if (enabled) return;
        OS os = OS.forName(System.getProperty("os.name"));
        Architecture arch = Architecture.current();

        String libName;
        if (os == OS.WINDOWS) {
            libName = "rust.dll";
        } else if (os == OS.LINUX) {
            libName = "librust.so";
        } else { // MACOS
            libName = "librust.dylib";
        }

        String resourcePath = "/packobf-natives/"
                + os.name().toLowerCase(Locale.ROOT)
                + "-"
                + arch.name().toLowerCase(Locale.ROOT)
                + "/"
                + libName;
        Path tempDir = Files.createTempDirectory("packobf-native-");
        Path extracted = Utils.extractFile(Native.class, resourcePath, tempDir);
        extracted.toFile().setReadable(true);
        extracted.toFile().setExecutable(true);

        System.load(extracted.toAbsolutePath().toString());
        extracted.toFile().deleteOnExit();
        tempDir.toFile().deleteOnExit();
        enabled = true;
    }

    enum OS {
        WINDOWS, LINUX, MACOS;

        public static OS forName(String os) {
            String osName = os.toLowerCase(Locale.ROOT);
            if (osName.contains("windows")) return WINDOWS;
            if (osName.contains("linux")) return LINUX;
            if (osName.contains("mac") || osName.contains("darwin") || osName.contains("osx")) return MACOS;
            throw new IllegalStateException("Unsupported OS: " + os);
        }
    }

    enum Architecture {
        X86_64,
        AARCH64;

        static Architecture current() {
            String arch = System.getProperty("os.arch")
                    .toLowerCase(Locale.ROOT);

            if (arch.equals("amd64") || arch.equals("x86_64")) {
                return X86_64;
            }

            if (arch.equals("aarch64") || arch.equals("arm64")) {
                return AARCH64;
            }

            throw new IllegalStateException("Unsupported architecture: " + arch);
        }
    }

}
