#define _GNU_SOURCE
#include <dlfcn.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

int rename(const char *from, const char *to) {
    int (*real_rename)(const char *, const char *) = dlsym(RTLD_NEXT, "rename");
    int rc = real_rename(from, to);
    if (rc == 0 && strcmp(to, getenv("TEST_READY_FILE")) == 0) {
        int sig = strcmp(getenv("TEST_SIGNAL"), "INT") == 0 ? SIGINT : SIGTERM;
        if (raise(sig) != 0)
            _exit(1);
        fprintf(stderr, "raised SIG%s before spin\n", getenv("TEST_SIGNAL"));
        while (access(getenv("TEST_ALLOW_SPIN"), F_OK) != 0)
            usleep(10000);
        fprintf(stderr, "ready file published, returning from rename to allow spin\n");
    }
    return rc;
}
