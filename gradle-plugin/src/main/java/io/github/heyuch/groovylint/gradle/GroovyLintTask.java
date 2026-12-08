package io.github.heyuch.groovylint.gradle;

import java.io.File;
import java.io.IOException;
import java.io.UncheckedIOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.Comparator;
import java.util.List;

import javax.inject.Inject;

import org.gradle.api.DefaultTask;
import org.gradle.api.GradleException;
import org.gradle.api.file.ConfigurableFileCollection;
import org.gradle.api.file.DirectoryProperty;
import org.gradle.api.file.RegularFileProperty;
import org.gradle.api.provider.ListProperty;
import org.gradle.api.provider.Property;
import org.gradle.api.tasks.Input;
import org.gradle.api.tasks.InputFile;
import org.gradle.api.tasks.InputFiles;
import org.gradle.api.tasks.Internal;
import org.gradle.api.tasks.Optional;
import org.gradle.api.tasks.OutputFile;
import org.gradle.api.tasks.PathSensitive;
import org.gradle.api.tasks.PathSensitivity;
import org.gradle.api.tasks.TaskAction;
import org.gradle.process.ExecOperations;
import org.gradle.work.DisableCachingByDefault;
import org.gradle.process.ExecResult;

/**
 * Runs the native groovylint executable for one source set.
 */
@DisableCachingByDefault(because = "The lint task delegates to an external analyzer and has no local outputs")
public abstract class GroovyLintTask extends DefaultTask {
    /** Source directories to analyze.
     *
     * @return source directories
     */
    @InputFiles
    @PathSensitive(PathSensitivity.RELATIVE)
    public abstract ConfigurableFileCollection getSourceDirectories();

    /** Analyzer command: {@code check} or {@code nullcheck}.
     *
     * @return the command
     */
    @Input
    public abstract Property<String> getCommand();

    /** Optional CodeNarc XML ruleset.
     *
     * @return the optional ruleset file
     */
    @InputFile
    @Optional
    @PathSensitive(PathSensitivity.RELATIVE)
    public abstract RegularFileProperty getConfigFile();

    /** Optional TOML nullness contract file.
     *
     * @return the optional contract file
     */
    @InputFile
    @Optional
    @PathSensitive(PathSensitivity.NONE)
    public abstract RegularFileProperty getNullcheckContracts();

    /** Nullcheck reporting mode.
     *
     * @return the nullcheck mode
     */
    @Input
    public abstract Property<String> getNullcheckMode();

    /** Optional debt baseline file.
     *
     * @return the optional baseline file
     */
    @InputFile
    @Optional
    @PathSensitive(PathSensitivity.RELATIVE)
    public abstract RegularFileProperty getBaseline();

    /** Optional project index to reuse instead of building one.
     *
     * <p>Internal rather than an input: the file is produced by another task in
     * the same build and may be absent when that task is skipped.
     *
     * @return the optional project index file
     */
    @Internal
    public abstract RegularFileProperty getProjectIndex();

    /** XML resources to report on.
     *
     * @return the resource files
     */
    @InputFiles
    @PathSensitive(PathSensitivity.RELATIVE)
    public abstract ConfigurableFileCollection getResources();

    /** Git ref for a three-point changed-files diff.
     *
     * @return the optional baseline ref
     */
    @Input
    @Optional
    public abstract Property<String> getChangedBaseline();

    /** Git ref for a two-point changed-files diff.
     *
     * @return the optional ref
     */
    @Input
    @Optional
    public abstract Property<String> getChangedSince();

    /** Comma-separated commits to take the file set from.
     *
     * @return the optional commit list
     */
    @Input
    @Optional
    public abstract Property<String> getChangedCommits();

    /** Output file for the `index` command.
     *
     * @return the index output file
     */
    @OutputFile
    @Optional
    public abstract RegularFileProperty getIndexOutput();

    /** Number of analyzer worker threads.
     *
     * @return the thread count
     */
    @Input
    public abstract Property<Integer> getThreads();

    /** Whether findings should fail the task.
     *
     * @return the ignore-failures flag
     */
    @Input
    public abstract Property<Boolean> getIgnoreFailures();

    /** Plugin version used to isolate extracted native binaries.
     *
     * @return the native binary cache version
     */
    @Input
    public abstract Property<String> getNativeVersion();

    /** Optional executable override for development and tests.
     *
     * @return the optional executable
     */
    @InputFile
    @Optional
    @PathSensitive(PathSensitivity.NONE)
    public abstract RegularFileProperty getExecutable();

    /** Project directory used as the analyzer working directory.
     *
     * @return the working directory
     */
    @Internal
    public abstract DirectoryProperty getWorkingDirectory();

    /** Gradle root project directory: module ids and the project-wide index
     * must be computed from the whole build, not from one module's source roots.
     *
     * @return the root project directory
     */
    @Internal
    public abstract DirectoryProperty getProjectRoot();

    /** Shared cache used to store extracted native binaries.
     *
     * @return the native cache directory
     */
    @Internal
    public abstract DirectoryProperty getNativeCacheDirectory();

    /** Path substrings the analyzer skips, e.g. {@code /src/test/}.
     *
     * @return the excluded path substrings
     */
    @Input
    public abstract ListProperty<String> getExclude();

    /** Whether to check only the changed files.
     *
     * @return the changed-only flag
     */
    @Input
    public abstract Property<Boolean> getChangedOnly();

    /** Files changed by this branch, produced by the build.
     *
     * @return the changed files
     */
    @InputFiles
    @PathSensitive(PathSensitivity.RELATIVE)
    public abstract ConfigurableFileCollection getChangedFiles();

    /** A list of changed paths produced outside Gradle.
     *
     * @return the optional changed-file list
     */
    @InputFile
    @Optional
    @PathSensitive(PathSensitivity.RELATIVE)
    public abstract RegularFileProperty getChangedFilesList();

    /** Exec operations used to launch the native analyzer.
     *
     * @return exec operations
     */
    @Inject
    protected abstract ExecOperations getExecOperations();

    /** Runs the analyzer over the configured source directories. */
    @TaskAction
    public void lint() {
        if ("index".equals(getCommand().get())) {
            runIndex();
            return;
        }
        List<File> sources = getSourceDirectories().getFiles().stream()
                .filter(File::isDirectory)
                .sorted(Comparator.comparing(File::getAbsolutePath))
                .toList();
        if (sources.isEmpty()) {
            // The aggregate task has no source-set directories: it analyzes the
            // project root once.
            if (getProjectRoot().isPresent()) {
                sources = List.of(getProjectRoot().get().getAsFile());
            } else {
                getLogger().lifecycle("groovylint: no Groovy source directories found");
                return;
            }
        }

        File binary = getExecutable().isPresent()
                ? getExecutable().get().getAsFile()
                : NativeBinary.extract(getNativeVersion().get(), getNativeCacheDirectory().get().getAsFile().toPath()).toFile();
        if (!binary.isFile()) {
            throw new GradleException("groovylint executable does not exist: " + binary);
        }

        List<String> changed = getChangedFiles().getFiles().stream()
                .map(File::getAbsolutePath)
                .sorted()
                .toList();
        if (getChangedOnly().get() && changed.isEmpty() && !getChangedFilesList().isPresent()) {
            getLogger().lifecycle("groovylint: no changed files, nothing to check");
            return;
        }

        List<String> arguments = new ArrayList<>();
        arguments.add(getCommand().get());
        if (getChangedFilesList().isPresent()) {
            arguments.add("--changed-files");
            arguments.add(getChangedFilesList().get().getAsFile().getAbsolutePath());
        } else if (getChangedOnly().get()) {
            Path list = writeChangedFileList(changed);
            arguments.add("--changed-files");
            arguments.add(list.toAbsolutePath().toString());
        }
        arguments.add("--threads");
        arguments.add(Integer.toString(Math.max(1, getThreads().get())));
        if (getProjectRoot().isPresent()) {
            arguments.add("--project-root");
            arguments.add(getProjectRoot().get().getAsFile().getAbsolutePath());
        }
        if (!"nullcheck".equals(getCommand().get())
                && !getExecutable().isPresent()
                && getProjectIndex().isPresent()
                && Files.isRegularFile(getProjectIndex().get().getAsFile().toPath())) {
            arguments.add("--project-index");
            arguments.add(getProjectIndex().get().getAsFile().getAbsolutePath());
        }
        if (!"nullcheck".equals(getCommand().get()) && !"index".equals(getCommand().get())) {
            for (File resource : getResources()) {
                arguments.add("--resource");
                arguments.add(resource.getAbsolutePath());
            }
        }
        if (getChangedBaseline().isPresent()) {
            arguments.add("--changed-baseline");
            arguments.add(getChangedBaseline().get());
        } else if (getChangedSince().isPresent()) {
            arguments.add("--changed-since");
            arguments.add(getChangedSince().get());
        } else if (getChangedCommits().isPresent()) {
            arguments.add("--changed-commits");
            arguments.add(getChangedCommits().get());
        }
        if ("nullcheck".equals(getCommand().get())) {
            arguments.add("--mode");
            arguments.add(getNullcheckMode().get());
            if (getNullcheckContracts().isPresent()) {
                arguments.add("--contracts");
                arguments.add(getNullcheckContracts().get().getAsFile().getAbsolutePath());
            }
        } else if (getConfigFile().isPresent()) {
            arguments.add("--config");
            arguments.add(getConfigFile().get().getAsFile().getAbsolutePath());
        }
        if (getBaseline().isPresent()) {
            arguments.add("--baseline");
            arguments.add(getBaseline().get().getAsFile().getAbsolutePath());
        }
        for (String pattern : getExclude().getOrElse(List.of())) {
            arguments.add("--exclude");
            arguments.add(pattern);
        }
        sources.stream().map(File::getAbsolutePath).forEach(arguments::add);

        Path workingDirectory = getWorkingDirectory().get().getAsFile().toPath();
        ExecResult result = getExecOperations().exec(spec -> {
            spec.setExecutable(binary);
            spec.setArgs(arguments);
            spec.setWorkingDir(workingDirectory.toFile());
            spec.setIgnoreExitValue(true);
        });

        int exitCode = result.getExitValue();
        if (exitCode == 1) {
            if (getIgnoreFailures().get()) {
                getLogger().warn("groovylint found violations; ignoring because ignoreFailures=true");
                return;
            }
            throw new GradleException(
                    "groovylint found violations. Fix the findings above or set groovylint.ignoreFailures = true.");
        }
        if (exitCode != 0) {
            throw new GradleException("groovylint failed with exit code " + exitCode);
        }
    }

    /** Runs `groovylint index` once for the whole build. */
    private void runIndex() {
        if (!getIndexOutput().isPresent() || !getProjectRoot().isPresent()) {
            throw new GradleException("groovylint index needs projectRoot and indexOutput");
        }
        File binary = (getExecutable().isPresent()
                ? getExecutable().get().getAsFile().toPath()
                : NativeBinary.extract(
                        getNativeVersion().get(),
                        getNativeCacheDirectory().get().getAsFile().toPath()))
                .toFile();
        if (!binary.isFile()) {
            throw new GradleException("groovylint executable does not exist: " + binary);
        }
        File root = getProjectRoot().get().getAsFile();
        File output = getIndexOutput().get().getAsFile();
        List<String> arguments = new ArrayList<>();
        arguments.add("index");
        arguments.add("--threads");
        arguments.add(Integer.toString(Math.max(1, getThreads().get())));
        arguments.add("--project-root");
        arguments.add(root.getAbsolutePath());
        arguments.add("--output");
        arguments.add(output.getAbsolutePath());
        arguments.add(root.getAbsolutePath());
        ExecResult result = getExecOperations().exec(spec -> {
            spec.setExecutable(binary);
            spec.setArgs(arguments);
            spec.setWorkingDir(getWorkingDirectory().get().getAsFile());
            spec.setIgnoreExitValue(true);
        });
        if (result.getExitValue() != 0) {
            throw new GradleException(
                    "groovylint failed to build the project index (exit code " + result.getExitValue() + ")");
        }
    }

    private Path writeChangedFileList(List<String> changed) {
        Path list = getTemporaryDir().toPath().resolve("changed-files.txt");
        try {
            Files.write(list, changed, StandardCharsets.UTF_8);
        } catch (IOException exception) {
            throw new UncheckedIOException("Unable to write the changed-file list", exception);
        }
        return list;
    }
}
