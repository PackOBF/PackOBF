package dev.misieur.packobf.progress;

import java.util.Objects;

public final class OptimizingProgress extends Progress {
    /**
     * The total number of files to optimize
     */
    private final int total;
    /**
     * The current file that PackOBF started to optimize
     */
    private final Current current;

    public OptimizingProgress(int total, Current current) {
        this.total = total;
        this.current = current;
    }

    public int total() {
        return total;
    }

    public Current current() {
        return current;
    }

    @Override
    public State state() {
        return State.OPTIMIZING;
    }

    public static final class Current {
        private final String name;
        private final int index;

        public Current(String name, int index) {
            this.name = name;
            this.index = index;
        }

        public String name() {
            return name;
        }

        public int index() {
            return index;
        }

        @Override
        public boolean equals(Object obj) {
            if (obj == this) return true;
            if (obj == null || obj.getClass() != this.getClass()) return false;
            Current that = (Current) obj;
            return Objects.equals(this.name, that.name) &&
                    this.index == that.index;
        }

        @Override
        public int hashCode() {
            return Objects.hash(name, index);
        }

        @Override
        public String toString() {
            return "Current[" +
                    "name=" + name + ", " +
                    "index=" + index + ']';
        }

        }
}
