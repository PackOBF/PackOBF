package dev.misieur.packobf.options;

public enum ShaderCompression {
    NONE(0),
    MINIFY(1),
    CONSERVATIVE(2),
    BALANCED(3),
    AGGRESSIVE(4);

    private final int value;

    ShaderCompression(int value) {
        this.value = value;
    }

    public int value() {
        return value;
    }
}
