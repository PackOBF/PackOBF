package me.misieur.packobf.options;

import me.misieur.packobf.annotations.NotNull;

import java.util.Objects;
import java.util.Optional;

public final class Options {
    @NotNull
    private final Compression compression;
    @NotNull
    private final ShaderCompression shaderCompression;
    @NotNull
    private final SoundQuality soundQuality;
    private final boolean renameFiles;
    private final boolean blockUnzipping;
    private final boolean corruptPngFiles;
    private final boolean rawJson;
    private final boolean keepUnknownFields;
    @NotNull
    private final Optional<Integer> numThreads;
    @NotNull
    private final Optional<MinecraftVersion> targetVersion;

    public Options(@NotNull Compression compression,
                   @NotNull ShaderCompression shaderCompression,
                   @NotNull SoundQuality soundQuality,
                   boolean renameFiles,
                   boolean blockUnzipping,
                   boolean corruptPngFiles,
                   @NotNull Optional<Integer> numThreads,
                   @NotNull Optional<MinecraftVersion> targetVersion
    ) {
        this(
                compression,
                shaderCompression,
                soundQuality,
                renameFiles,
                blockUnzipping,
                corruptPngFiles,
                false,
                false,
                numThreads,
                targetVersion
        );
    }

    public Options(@NotNull Compression compression,
                   @NotNull ShaderCompression shaderCompression,
                   @NotNull SoundQuality soundQuality,
                   boolean renameFiles,
                   boolean blockUnzipping,
                   boolean corruptPngFiles,
                   boolean rawJson,
                   @NotNull Optional<Integer> numThreads,
                   @NotNull Optional<MinecraftVersion> targetVersion
    ) {
        this(
                compression,
                shaderCompression,
                soundQuality,
                renameFiles,
                blockUnzipping,
                corruptPngFiles,
                rawJson,
                false,
                numThreads,
                targetVersion
        );
    }

    public Options(@NotNull Compression compression,
                   @NotNull ShaderCompression shaderCompression,
                   @NotNull SoundQuality soundQuality,
                   boolean renameFiles,
                   boolean blockUnzipping,
                   boolean corruptPngFiles,
                   boolean rawJson,
                   boolean keepUnknownFields,
                   @NotNull Optional<Integer> numThreads,
                   @NotNull Optional<MinecraftVersion> targetVersion
    ) {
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

    public static Options fast() {
        return new Options(
                Compression.FAST,
                ShaderCompression.NONE,
                SoundQuality.ORIGINAL,
                false,
                false,
                true,
                Optional.empty(),
                Optional.empty()
        );
    }

    public static Options normal() {
        return new Options(
                Compression.NORMAL,
                ShaderCompression.NONE,
                SoundQuality.DYNAMIC,
                false,
                false,
                true,
                Optional.empty(),
                Optional.empty()
        );
    }

    public static Options best() {
        return new Options(
                Compression.BEST,
                ShaderCompression.NONE,
                SoundQuality.DYNAMIC,
                true,
                true,
                true,
                Optional.empty(),
                Optional.empty()
        );
    }

    public static Options ultra() {
        return new Options(
                Compression.ULTRA,
                ShaderCompression.NONE,
                SoundQuality.DYNAMIC,
                true,
                true,
                true,
                Optional.empty(),
                Optional.empty()
        );
    }

    @NotNull
    public Compression compression() {
        return compression;
    }

    @NotNull
    public ShaderCompression shaderCompression() {
        return shaderCompression;
    }

    @NotNull
    public SoundQuality soundQuality() {
        return soundQuality;
    }

    public boolean renameFiles() {
        return renameFiles;
    }

    public boolean blockUnzipping() {
        return blockUnzipping;
    }

    public boolean corruptPngFiles() {
        return corruptPngFiles;
    }

    public boolean rawJson() {
        return rawJson;
    }

    public boolean keepUnknownFields() {
        return keepUnknownFields;
    }

    @NotNull
    public Optional<Integer> numThreads() {
        return numThreads;
    }

    @NotNull
    public Optional<MinecraftVersion> targetVersion() {
        return targetVersion;
    }

    @Override
    public boolean equals(Object obj) {
        if (obj == this) return true;
        if (obj == null || obj.getClass() != this.getClass()) return false;
        Options that = (Options) obj;
        return Objects.equals(this.compression, that.compression) &&
                Objects.equals(this.shaderCompression, that.shaderCompression) &&
                Objects.equals(this.soundQuality, that.soundQuality) &&
                this.renameFiles == that.renameFiles &&
                this.blockUnzipping == that.blockUnzipping &&
                this.corruptPngFiles == that.corruptPngFiles &&
                this.rawJson == that.rawJson &&
                this.keepUnknownFields == that.keepUnknownFields &&
                Objects.equals(this.numThreads, that.numThreads) &&
                Objects.equals(this.targetVersion, that.targetVersion);
    }

    @Override
    public int hashCode() {
        return Objects.hash(compression, shaderCompression, soundQuality, renameFiles, blockUnzipping, corruptPngFiles, rawJson, keepUnknownFields, numThreads, targetVersion);
    }

    @Override
    public String toString() {
        return "Options[" +
                "compression=" + compression + ", " +
                "shaderCompression=" + shaderCompression + ", " +
                "soundQuality=" + soundQuality + ", " +
                "renameFiles=" + renameFiles + ", " +
                "blockUnzipping=" + blockUnzipping + ", " +
                "corruptPngFiles=" + corruptPngFiles + ", " +
                "rawJson=" + rawJson + ", " +
                "keepUnknownFields=" + keepUnknownFields + ", " +
                "numThreads=" + numThreads + ", " +
                "targetVersion=" + targetVersion + ']';
    }

}
