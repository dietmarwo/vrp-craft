#define _GNU_SOURCE
#include <errno.h>
#include <stdio.h>
#include <stdlib.h>
#include <sys/resource.h>
#include <sys/wait.h>
#include <unistd.h>

/* Fork from this small executable so wait4 does not carry the larger Python
   harness's high-water RSS into a short-lived target process. */
int main(int argc, char **argv)
{
    if (argc < 3)
        return 2;
    pid_t child = fork();
    if (child < 0) {
        perror("fork");
        return 2;
    }
    if (child == 0) {
        execvp(argv[2], &argv[2]);
        perror("execvp");
        _exit(127);
    }

    struct rusage usage;
    int status;
    pid_t result;
    do {
        result = wait4(child, &status, 0, &usage);
    } while (result < 0 && errno == EINTR);
    if (result < 0) {
        perror("wait4");
        return 2;
    }

    FILE *metrics = fopen(argv[1], "w");
    if (metrics == NULL) {
        perror("fopen");
        return 2;
    }
    fprintf(metrics, "%ld\t%.6f\t%.6f\n", usage.ru_maxrss,
        usage.ru_utime.tv_sec + usage.ru_utime.tv_usec * 1e-6,
        usage.ru_stime.tv_sec + usage.ru_stime.tv_usec * 1e-6);
    if (fclose(metrics) != 0) {
        perror("fclose");
        return 2;
    }
    if (WIFEXITED(status))
        return WEXITSTATUS(status);
    if (WIFSIGNALED(status))
        return 128 + WTERMSIG(status);
    return 2;
}
