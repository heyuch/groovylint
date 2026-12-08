package io.github.heyuch.groovylint.gradle;

import java.util.List;
import java.util.Locale;

import org.gradle.api.Plugin;
import org.gradle.api.Project;
import org.gradle.api.Task;
import org.gradle.api.tasks.SourceSetContainer;
import org.gradle.api.tasks.TaskProvider;

/**
 * Gradle integration for the groovylint native analyzer.
 */
public final class GroovyLintPlugin implements Plugin<Project> {
    private static final String EXTENSION_NAME = "groovylint";
    private static final String AGGREGATE_TASK = "groovylint";

    /**
     * Applies the groovylint extension, tasks, and verification hooks.
     *
     * @param project target project
     */
    @Override
    public void apply(Project project) {
        GroovyLintExtension extension = project.getExtensions().create(
                EXTENSION_NAME, GroovyLintExtension.class);
        extension.getThreads().convention(Math.max(1, Runtime.getRuntime().availableProcessors()));
        extension.getIgnoreFailures().convention(false);
        extension.getNullcheckMode().convention("conservative");
        extension.getExclude().convention(List.of());
        extension.getChangedOnly().convention(false);
        extension.getCommand().convention("check");
        String nativeVersion = pluginVersion();

        TaskProvider<Task> nullcheckAggregate = project.getTasks().register("groovylintNullcheck", task -> {
            task.setGroup("verification");
            task.setDescription("Runs nullcheck on all source sets.");
        });

        Project rootProject = project.getRootProject();
        TaskProvider<GroovyLintTask> indexTask = indexTask(rootProject, extension, nativeVersion);
        if (project == rootProject) {
            aggregateTask(project, extension, indexTask, nativeVersion);
        }

        project.getPluginManager().withPlugin("java", appliedPlugin -> configureSourceSets(
                project, extension, nullcheckAggregate, nativeVersion, indexTask));
    }

    /**
     * Registers the single-run `groovylint` task on the root project.
     *
     * One analyzer invocation covers the whole build: the CLI is project-level, so
     * splitting the aggregate into per-module invocations only adds process,
     * discovery and index-loading overhead. Per-module tasks stay available for
     * targeted runs ({@code :module:groovylintMain}).
     */
    private static void aggregateTask(
            Project rootProject,
            GroovyLintExtension extension,
            TaskProvider<GroovyLintTask> indexTask,
            String nativeVersion) {
        if (rootProject.getTasks().getNames().contains(AGGREGATE_TASK)) {
            return;
        }
        rootProject.getTasks().register(AGGREGATE_TASK, GroovyLintTask.class, lint -> {
            lint.setGroup("verification");
            lint.setDescription("Runs groovylint once for the whole build.");
            lint.getCommand().set(extension.getCommand());
            lint.getConfigFile().set(extension.getConfigFile());
            lint.getProjectRoot().set(rootProject.getLayout().getProjectDirectory());
            lint.getChangedBaseline().set(extension.getChangedBaseline());
            lint.getChangedSince().set(extension.getChangedSince());
            lint.getChangedCommits().set(extension.getChangedCommits());
            lint.getChangedOnly().set(false);
            lint.getResources().from(extension.getResources());
            lint.getNullcheckMode().set(extension.getNullcheckMode());
            lint.getExclude().set(extension.getExclude());
            lint.getThreads().set(extension.getThreads());
            lint.getIgnoreFailures().set(extension.getIgnoreFailures());
            lint.getNativeVersion().set(nativeVersion);
            lint.getExecutable().set(extension.getExecutable());
            lint.getWorkingDirectory().set(rootProject.getLayout().getProjectDirectory());
            lint.getProjectIndex().set(indexTask.flatMap(GroovyLintTask::getIndexOutput));
            lint.dependsOn(indexTask);
            lint.getNativeCacheDirectory().set(
                    new java.io.File(rootProject.getGradle().getGradleUserHomeDir(), "caches/groovylint"));
        }).configure(lint -> lint.getOutputs().upToDateWhen(spec -> false));
    }

    /**
     * Registers one `groovylintIndex` task on the root project and returns it.
     *
     * Every module task reuses the index instead of scanning the whole project
     * again. The task is skipped when an explicit `executable` is configured:
     * that override exists for tests and local experiments, which manage their
     * own invocation.
     */
    private static TaskProvider<GroovyLintTask> indexTask(
            Project rootProject,
            GroovyLintExtension extension,
            String nativeVersion) {
        String name = "groovylintIndex";
        if (rootProject.getTasks().getNames().contains(name)) {
            return rootProject.getTasks().named(name, GroovyLintTask.class);
        }
        TaskProvider<GroovyLintTask> task = rootProject.getTasks().register(
                name, GroovyLintTask.class, lint -> {
                    lint.setGroup("verification");
                    lint.setDescription("Builds the groovylint project index once for all lint tasks.");
                    lint.getCommand().set("index");
                    lint.getProjectRoot().set(rootProject.getLayout().getProjectDirectory());
                    lint.getIndexOutput().set(
                            rootProject.getLayout().getBuildDirectory().file("groovylint/project-index.json"));
                    lint.getThreads().set(extension.getThreads());
                    lint.getIgnoreFailures().set(false);
                    lint.getChangedOnly().set(false);
                    lint.getNullcheckMode().set(extension.getNullcheckMode());
                    lint.getExclude().set(extension.getExclude());
                    lint.getNativeVersion().set(nativeVersion);
                    lint.getExecutable().set(extension.getExecutable());
                    lint.getWorkingDirectory().set(rootProject.getLayout().getProjectDirectory());
                    lint.getNativeCacheDirectory().set(
                            new java.io.File(rootProject.getGradle().getGradleUserHomeDir(), "caches/groovylint"));
                });
        task.configure(lint -> lint.onlyIf(spec -> !extension.getExecutable().isPresent()));
        task.configure(lint -> lint.getOutputs().upToDateWhen(spec -> false));
        return task;
    }

    private static void configureSourceSets(
            Project project,
            GroovyLintExtension extension,
            TaskProvider<Task> nullcheckAggregate,
            String nativeVersion,
            TaskProvider<GroovyLintTask> indexTask) {
        SourceSetContainer sourceSets = project.getExtensions().getByType(SourceSetContainer.class);
        sourceSets.all(sourceSet -> {
            String taskName = AGGREGATE_TASK + capitalize(sourceSet.getName());
            TaskProvider<GroovyLintTask> task = project.getTasks().register(
                    taskName, GroovyLintTask.class, lint -> {
                        lint.setGroup("verification");
                        lint.setDescription("Runs groovylint on the "
                                + sourceSet.getName() + " source set.");
                        lint.getCommand().set(extension.getCommand());
                        lint.getNullcheckMode().set(extension.getNullcheckMode());
                        lint.getSourceDirectories().from(sourceSet.getAllSource().getSrcDirs());
                        lint.getConfigFile().set(extension.getConfigFile());
                        lint.getBaseline().set(extension.getBaseline());
                        lint.getThreads().set(extension.getThreads());
                        lint.getIgnoreFailures().set(extension.getIgnoreFailures());
                        lint.getNativeVersion().set(nativeVersion);
                        lint.getExecutable().set(extension.getExecutable());
                        lint.getExclude().set(extension.getExclude());
                        lint.getChangedOnly().set(extension.getChangedOnly());
                        lint.getChangedFiles().from(extension.getChangedFiles());
                        lint.getChangedFilesList().set(extension.getChangedFilesList());
                        lint.getWorkingDirectory().set(project.getLayout().getProjectDirectory());
                        lint.getProjectRoot().set(project.getRootProject().getLayout().getProjectDirectory());
                        lint.getProjectIndex().set(indexTask.flatMap(GroovyLintTask::getIndexOutput));
                        lint.dependsOn(indexTask);
                        // The analyzer has no outputs Gradle can compare; always run.
                        lint.getOutputs().upToDateWhen(spec -> false);
                        lint.getNativeCacheDirectory().set(
                                new java.io.File(project.getGradle().getGradleUserHomeDir(), "caches/groovylint"));
                    });

            project.getTasks().named("check").configure(check -> check.dependsOn(task));

            String nullcheckTaskName = "groovylintNullcheck" + capitalize(sourceSet.getName());
            TaskProvider<GroovyLintTask> nullcheckTask = project.getTasks().register(
                    nullcheckTaskName, GroovyLintTask.class, lint -> {
                        lint.setGroup("verification");
                        lint.setDescription("Runs nullcheck on the "
                                + sourceSet.getName() + " source set.");
                        lint.getCommand().set("nullcheck");
                        lint.getNullcheckMode().set(extension.getNullcheckMode());
                        lint.getNullcheckContracts().set(extension.getNullcheckContracts());
                        lint.getBaseline().set(extension.getBaseline());
                        lint.getSourceDirectories().from(sourceSet.getAllSource().getSrcDirs());
                        lint.getThreads().set(extension.getThreads());
                        lint.getIgnoreFailures().set(extension.getIgnoreFailures());
                        lint.getNativeVersion().set(nativeVersion);
                        lint.getExecutable().set(extension.getExecutable());
                        lint.getExclude().set(extension.getExclude());
                        lint.getChangedOnly().set(extension.getChangedOnly());
                        lint.getChangedFiles().from(extension.getChangedFiles());
                        lint.getChangedFilesList().set(extension.getChangedFilesList());
                        lint.getWorkingDirectory().set(project.getLayout().getProjectDirectory());
                        lint.getProjectRoot().set(project.getRootProject().getLayout().getProjectDirectory());
                        lint.getNativeCacheDirectory().set(
                                new java.io.File(project.getGradle().getGradleUserHomeDir(), "caches/groovylint"));
                    });
            nullcheckAggregate.configure(aggregateTask -> aggregateTask.dependsOn(nullcheckTask));
        });
    }

    private static String capitalize(String value) {
        if (value.isEmpty()) {
            return value;
        }
        return value.substring(0, 1).toUpperCase(Locale.ROOT) + value.substring(1);
    }

    private static String pluginVersion() {
        Package pluginPackage = GroovyLintPlugin.class.getPackage();
        String version = pluginPackage == null ? null : pluginPackage.getImplementationVersion();
        return version == null ? "dev" : version;
    }
}
