package io.github.heyuch.groovylint.gradle;

import org.gradle.api.file.ConfigurableFileCollection;
import org.gradle.api.file.RegularFileProperty;
import org.gradle.api.provider.ListProperty;
import org.gradle.api.provider.Property;

/**
 * Configuration for the {@code groovylint} Gradle plugin.
 */
public abstract class GroovyLintExtension {
    /**
     * Optional CodeNarc XML ruleset. When absent, groovylint's vendored CodeNarc
     * basic ruleset is used.
     *
     * @return the optional ruleset file
     */
    public abstract RegularFileProperty getConfigFile();

    /**
     * Number of analyzer worker threads. Defaults to the number of available processors.
     *
     * @return the thread count
     */
    public abstract Property<Integer> getThreads();

    /**
     * Whether findings should fail the Gradle task. Defaults to {@code false}.
     *
     * @return the ignore-failures flag
     */
    public abstract Property<Boolean> getIgnoreFailures();

    /**
     * Nullcheck reporting mode: {@code conservative} or {@code inferred}.
     *
     * @return the nullcheck mode
     */
    public abstract Property<String> getNullcheckMode();

    /**
     * Optional TOML contract file for nullcheck.
     *
     * @return the optional contract file
     */
    public abstract RegularFileProperty getNullcheckContracts();

    /**
     * Analyzer command for the lint tasks: {@code check} (default) or
     * {@code analyze}. {@code analyze} also runs the configured architecture,
     * nullness and project rules.
     *
     * @return the analyzer command
     */
    public abstract Property<String> getCommand();

    /**
     * XML resources to report on (files or directories), for resource rules such
     * as Liquibase. Every changelog under the project is still read for context.
     *
     * @return the resource files
     */
    public abstract ConfigurableFileCollection getResources();

    /**
     * Git ref the aggregate `groovylint` task compares against (three-point diff),
     * for example {@code origin/develop}.
     *
     * @return the optional baseline ref
     */
    public abstract Property<String> getChangedBaseline();

    /**
     * Git ref the aggregate task compares against (two-point diff).
     *
     * @return the optional ref
     */
    public abstract Property<String> getChangedSince();

    /**
     * Comma-separated commits the aggregate task takes its file set from.
     *
     * @return the optional commit list
     */
    public abstract Property<String> getChangedCommits();

    /**
     * Optional project index produced by `groovylint index`. When set, the task
     * reuses it instead of rebuilding the index.
     *
     * @return the optional project index file
     */
    public abstract RegularFileProperty getProjectIndex();

    /**
     * Optional debt baseline file. Findings recorded there do not fail the task.
     *
     * @return the optional baseline file
     */
    public abstract RegularFileProperty getBaseline();

    /**
     * Optional executable override, primarily for local development and tests.
     * When set, no embedded binary is extracted.
     *
     * @return the optional executable
     */
    public abstract RegularFileProperty getExecutable();

    /**
     * Path substrings to skip, so a main-only gate can mirror what CI checks.
     *
     * <p>For example {@code exclude.add('/src/test/')} leaves test sources out, and
     * {@code exclude.add('Test.groovy')} drops test classes while keeping the helper
     * classes that live in test source sets.
     *
     * @return the excluded path substrings
     */
    public abstract ListProperty<String> getExclude();

    /**
     * Whether to check only {@link #getChangedFiles() changed files}.
     *
     * <p>When enabled and the changed set is empty, the task is skipped and the
     * build stays green — that is what a pull request with no Groovy change needs.
     *
     * @return the changed-only flag
     */
    public abstract Property<Boolean> getChangedOnly();

    /**
     * The files this branch changed, produced by the build (for example from a
     * {@code changed-files.gradle} script). Only read when
     * {@link #getChangedOnly()} is enabled.
     *
     * @return the changed files
     */
    public abstract ConfigurableFileCollection getChangedFiles();

    /**
     * A file holding the changed paths, one per line, produced outside Gradle —
     * for environments where the build cannot run {@code git} itself.
     *
     * <p>When set, it is passed to the analyzer unchanged and implies
     * changed-only mode.
     *
     * @return the optional changed-file list
     */
    public abstract RegularFileProperty getChangedFilesList();
}
