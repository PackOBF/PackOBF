package packobf.harness;

import java.io.BufferedReader;
import java.io.InputStreamReader;
import java.lang.instrument.Instrumentation;
import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.nio.charset.StandardCharsets;
import java.util.Arrays;
import java.util.Collection;
import java.util.concurrent.BlockingQueue;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.LinkedBlockingQueue;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicBoolean;

/**
 * Lightweight JVM agent that lets tools/test_packs_in_mc.py test many resource packs
 * inside a single persistent Minecraft client via PackRepository + reloadResourcePacks().
 */
public final class PackReloadAgent {
    private static final BlockingQueue<String> COMMAND_QUEUE = new LinkedBlockingQueue<>();
    private static final AtomicBoolean EXITING = new AtomicBoolean(false);

    private PackReloadAgent() {}

    public static void premain(String agentArgs, Instrumentation inst) {
        Thread stdinWatcher = new Thread(PackReloadAgent::watchStdin, "PackOBF-StdinWatcher");
        stdinWatcher.setDaemon(true);
        stdinWatcher.start();

        Thread harness = new Thread(PackReloadAgent::runLoop, "PackOBF-ReloadHarness");
        harness.setDaemon(true);
        harness.start();
    }

    /**
     * Terminate the JVM reliably even if LWJGL/GLFW/OpenAL shutdown hooks hang.
     */
    private static void forceExit(int code) {
        if (!EXITING.compareAndSet(false, true)) {
            return;
        }
        Thread watchdog = new Thread(() -> {
            try {
                Thread.sleep(2000);
            } catch (InterruptedException ignored) {
                // fall through to halt
            }
            Runtime.getRuntime().halt(code);
        }, "PackOBF-HaltWatchdog");
        watchdog.setDaemon(true);
        watchdog.start();
        System.exit(code);
    }

    /**
     * Continuously monitor stdin from process startup so QUIT or parent-process death (EOF)
     * closes Minecraft immediately even while booting or blocked in a stuck reload.
     */
    private static void watchStdin() {
        try (BufferedReader reader = new BufferedReader(new InputStreamReader(System.in, StandardCharsets.UTF_8))) {
            String line;
            while ((line = reader.readLine()) != null) {
                line = line.trim();
                if (line.isEmpty()) {
                    continue;
                }
                if (line.equals("QUIT")) {
                    forceExit(0);
                    return;
                }
                COMMAND_QUEUE.put(line);
            }
        } catch (Throwable ignored) {
            // Stream closed or interrupted; fall through to exit.
        }
        forceExit(0);
    }

    private static Method findMethod(Class<?> cls, String name, Class<?>... params) throws NoSuchMethodException {
        try {
            Method m = cls.getMethod(name, params);
            m.setAccessible(true);
            return m;
        } catch (NoSuchMethodException ignored) {
            // Search declared methods along superclass hierarchy
        }
        for (Class<?> cur = cls; cur != null; cur = cur.getSuperclass()) {
            try {
                Method m = cur.getDeclaredMethod(name, params);
                m.setAccessible(true);
                return m;
            } catch (NoSuchMethodException ignored) {
                // continue walking up
            }
        }
        throw new NoSuchMethodException(cls.getName() + "." + name + Arrays.toString(params));
    }

    private static Method findOptionalMethod(Class<?> cls, String name, Class<?>... params) {
        if (name == null || name.isEmpty()) {
            return null;
        }
        try {
            return findMethod(cls, name, params);
        } catch (NoSuchMethodException ignored) {
            return null;
        }
    }

    private static Field findOptionalField(Class<?> cls, String name) {
        if (name == null || name.isEmpty()) {
            return null;
        }
        try {
            Field f = cls.getField(name);
            f.setAccessible(true);
            return f;
        } catch (NoSuchFieldException ignored) {
            // Search declared fields along superclass hierarchy
        }
        for (Class<?> cur = cls; cur != null; cur = cur.getSuperclass()) {
            try {
                Field f = cur.getDeclaredField(name);
                f.setAccessible(true);
                return f;
            } catch (NoSuchFieldException ignored) {
                // continue walking up
            }
        }
        return null;
    }

    /**
     * Returns true if Minecraft currently has a LoadingOverlay (or any Overlay) active.
     * Supports both 1.21.x/26.1 (Minecraft.getOverlay()) and 26.2+ (Minecraft.gui.overlay()).
     */
    private static boolean isOverlayActive(Object mcInstance, Method getOverlay, Field guiField, Method guiOverlayMethod) {
        try {
            if (getOverlay != null) {
                return getOverlay.invoke(mcInstance) != null;
            }
            if (guiField != null && guiOverlayMethod != null) {
                Object gui = guiField.get(mcInstance);
                if (gui != null) {
                    return guiOverlayMethod.invoke(gui) != null;
                }
            }
        } catch (Throwable ignored) {
            // Treat reflection errors as no active overlay so callers don't spin forever
        }
        return false;
    }

    private static void emit(String line) {
        System.out.println(line);
        System.out.flush();
    }

    private static void runLoop() {
        String mcClassName = System.getProperty("packobf.mcClass", "net.minecraft.client.Minecraft");
        String getInstanceName = System.getProperty("packobf.getInstance", "getInstance");
        String getOverlayName = System.getProperty("packobf.getOverlay", "getOverlay");
        String isGameLoadFinishedName = System.getProperty("packobf.isGameLoadFinished", "isGameLoadFinished");
        String getRepoName = System.getProperty("packobf.getRepo", "getResourcePackRepository");
        String reloadName = System.getProperty("packobf.reload", "reloadResourcePacks");
        String executeName = System.getProperty("packobf.execute", "execute");
        String repoReloadName = System.getProperty("packobf.repoReload", "reload");
        String repoSetSelectedName = System.getProperty("packobf.repoSetSelected", "setSelected");
        String repoGetSelectedIdsName = System.getProperty("packobf.repoGetSelectedIds", "getSelectedIds");
        long reloadTimeoutSec = Long.getLong("packobf.reloadTimeoutSec", 90L);

        try {
            Class<?> mcClass = null;
            Method getInstance = null;
            Object mc = null;

            long deadline = System.nanoTime() + TimeUnit.SECONDS.toNanos(120);
            while (mc == null && System.nanoTime() < deadline && !EXITING.get()) {
                try {
                    if (mcClass == null) {
                        mcClass = Class.forName(mcClassName, false, ClassLoader.getSystemClassLoader());
                        getInstance = findMethod(mcClass, getInstanceName);
                    }
                    mc = getInstance.invoke(null);
                } catch (ClassNotFoundException ignored) {
                    // Main hasn't loaded Minecraft yet
                }
                if (mc == null) {
                    Thread.sleep(25);
                }
            }
            if (EXITING.get()) {
                return;
            }
            if (mc == null || mcClass == null) {
                emit("@@PACKOBF_UNSUPPORTED Timed out waiting for Minecraft.getInstance()@@");
                forceExit(42);
                return;
            }
            final Object mcInstance = mc;

            Method getOverlay = findOptionalMethod(mcClass, getOverlayName);
            Method isGameLoadFinished = findOptionalMethod(mcClass, isGameLoadFinishedName);
            Method getRepo = findMethod(mcClass, getRepoName);
            Method reloadResourcePacks = findMethod(mcClass, reloadName);
            Method execute = findMethod(mcClass, executeName, Runnable.class);

            // Wait until Minecraft.<init>() completes and the main render loop is ticking
            CountDownLatch loopStarted = new CountDownLatch(1);
            execute.invoke(mcInstance, (Runnable) loopStarted::countDown);
            while (!loopStarted.await(50, TimeUnit.MILLISECONDS)) {
                if (EXITING.get()) {
                    return;
                }
                if (System.nanoTime() >= deadline) {
                    emit("@@PACKOBF_UNSUPPORTED Timed out waiting for Minecraft render loop@@");
                    forceExit(42);
                    return;
                }
            }

            // MC 26.2+ moved getOverlay() to Minecraft.gui.overlay()
            Field guiField = null;
            Method guiOverlayMethod = null;
            if (getOverlay == null) {
                guiField = findOptionalField(mcClass, "gui");
                if (guiField != null) {
                    Object gui = guiField.get(mcInstance);
                    if (gui != null) {
                        guiOverlayMethod = findOptionalMethod(gui.getClass(), "overlay");
                    }
                }
            }

            // Wait until the initial vanilla game load / LoadingOverlay finishes
            while (System.nanoTime() < deadline && !EXITING.get()) {
                boolean loadDone = isGameLoadFinished == null || Boolean.TRUE.equals(isGameLoadFinished.invoke(mcInstance));
                boolean overlayGone = !isOverlayActive(mcInstance, getOverlay, guiField, guiOverlayMethod);
                if (loadDone && overlayGone) {
                    break;
                }
                Thread.sleep(20);
            }
            if (EXITING.get()) {
                return;
            }

            final Object repo = getRepo.invoke(mcInstance);
            Class<?> repoClass = repo.getClass();
            final Method repoReload = findMethod(repoClass, repoReloadName);
            final Method repoSetSelected = findMethod(repoClass, repoSetSelectedName, Collection.class);
            final Method repoGetSelectedIds = findMethod(repoClass, repoGetSelectedIdsName);

            emit("@@PACKOBF_READY@@");

            while (!EXITING.get()) {
                String command = COMMAND_QUEUE.poll(100, TimeUnit.MILLISECONDS);
                if (command == null) {
                    continue;
                }
                if (!command.startsWith("TEST ")) {
                    continue;
                }
                String[] parts = command.split(" ", 3);
                if (parts.length < 3) {
                    continue;
                }
                final String token = parts[1];
                final String packId = parts[2];
                final CountDownLatch reloadStarted = new CountDownLatch(1);
                final CountDownLatch done = new CountDownLatch(1);
                final AtomicBoolean completed = new AtomicBoolean(false);

                execute.invoke(mcInstance, (Runnable) () -> {
                    emit("@@PACKOBF_BEGIN " + token + "@@");
                    try {
                        repoReload.invoke(repo);
                        repoSetSelected.invoke(repo, Arrays.asList("vanilla", packId));
                        Collection<?> selected = (Collection<?>) repoGetSelectedIds.invoke(repo);
                        if (selected == null || !selected.contains(packId)) {
                            if (completed.compareAndSet(false, true)) {
                                emit("@@PACKOBF_END " + token + " REJECTED@@");
                            }
                            done.countDown();
                            return;
                        }
                        CompletableFuture<?> future = (CompletableFuture<?>) reloadResourcePacks.invoke(mcInstance);
                        reloadStarted.countDown();
                        future.whenComplete((ignored, err) -> {
                            if (completed.compareAndSet(false, true)) {
                                if (err != null) {
                                    emit("@@PACKOBF_END " + token + " ERROR " + err + "@@");
                                } else {
                                    emit("@@PACKOBF_END " + token + " OK@@");
                                }
                            }
                            done.countDown();
                        });
                    } catch (Throwable t) {
                        t.printStackTrace(System.out);
                        if (completed.compareAndSet(false, true)) {
                            emit("@@PACKOBF_END " + token + " ERROR " + t + "@@");
                        }
                        reloadStarted.countDown();
                        done.countDown();
                    }
                });

                long testDeadline = System.nanoTime() + TimeUnit.SECONDS.toNanos(Math.max(10L, reloadTimeoutSec));
                boolean hasOverlayAccessor = (getOverlay != null) || (guiField != null && guiOverlayMethod != null);
                while (!done.await(50, TimeUnit.MILLISECONDS)) {
                    if (EXITING.get()) {
                        return;
                    }
                    if (reloadStarted.getCount() == 0) {
                        // Minecraft's reloadResourcePacks() never completes its returned CompletableFuture
                        // when a pack fails to load and triggers rollbackResourcePacks()/clearResourcePacksOnError().
                        // Detect that rollback by observing packId being evicted from PackRepository.getSelectedIds().
                        Collection<?> currentSelected = (Collection<?>) repoGetSelectedIds.invoke(repo);
                        if (currentSelected == null || !currentSelected.contains(packId)) {
                            // Wait briefly for Minecraft's vanilla recovery reload to finish so its logs
                            // don't bleed into the next pack's test output.
                            if (hasOverlayAccessor) {
                                long recoveryDeadline = System.nanoTime() + TimeUnit.SECONDS.toNanos(15);
                                while (System.nanoTime() < recoveryDeadline && !EXITING.get()) {
                                    if (!isOverlayActive(mcInstance, getOverlay, guiField, guiOverlayMethod)) {
                                        break;
                                    }
                                    Thread.sleep(25);
                                }
                            } else {
                                Thread.sleep(500);
                            }
                            if (completed.compareAndSet(false, true)) {
                                emit("@@PACKOBF_END " + token + " ERROR rollback@@");
                            }
                            break;
                        }
                    }
                    if (System.nanoTime() >= testDeadline) {
                        if (completed.compareAndSet(false, true)) {
                            emit("@@PACKOBF_END " + token + " ERROR timeout@@");
                        }
                        break;
                    }
                }
            }
            forceExit(0);
        } catch (Throwable t) {
            t.printStackTrace(System.out);
            emit("@@PACKOBF_UNSUPPORTED " + t + "@@");
            forceExit(42);
        }
    }
}
