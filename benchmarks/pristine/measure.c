#define _DEFAULT_SOURCE
#include <errno.h>
#include <stdio.h>
#include <stdlib.h>
#include <sys/resource.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

static double milliseconds(struct timeval elapsed) {
    return 1000.0 * elapsed.tv_sec + elapsed.tv_usec / 1000.0;
}

static double wall_milliseconds(struct timespec start, struct timespec end) {
    return 1000.0 * (end.tv_sec - start.tv_sec) +
           (end.tv_nsec - start.tv_nsec) / 1000000.0;
}

int main(int argc, char **argv) {
    if (argc < 3) {
        fputs("usage: measure METRICS_FILE COMMAND [ARGUMENT ...]\n", stderr);
        return 2;
    }
    struct timespec started, finished;
    if (clock_gettime(CLOCK_MONOTONIC, &started) != 0) {
        perror("clock_gettime");
        return 2;
    }
    pid_t pid = fork();
    if (pid < 0) {
        perror("fork");
        return 2;
    }
    if (pid == 0) {
        execvp(argv[2], &argv[2]);
        perror("execvp");
        _exit(127);
    }
    struct rusage usage;
    int status;
    pid_t waited;
    do {
        waited = wait4(pid, &status, 0, &usage);
    } while (waited < 0 && errno == EINTR);
    if (waited < 0) {
        perror("wait4");
        return 2;
    }
    if (clock_gettime(CLOCK_MONOTONIC, &finished) != 0) {
        perror("clock_gettime");
        return 2;
    }
    FILE *metrics = fopen(argv[1], "w");
    if (metrics == NULL) {
        perror("fopen metrics");
        return 2;
    }
    fprintf(metrics,
            "{\"elapsed_ms\": %.6f, \"peak_rss_kib\": %ld, "
            "\"user_ms\": %.6f, \"system_ms\": %.6f}\n",
            wall_milliseconds(started, finished), usage.ru_maxrss,
            milliseconds(usage.ru_utime), milliseconds(usage.ru_stime));
    if (fclose(metrics) != 0) {
        perror("fclose metrics");
        return 2;
    }
    return WIFEXITED(status) ? WEXITSTATUS(status) : 128 + WTERMSIG(status);
}
