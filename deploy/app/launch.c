// The framework reads SERVER_HOST and SERVER_PORT, not PORT. The runtime image has no shell to
// map one onto the other, so this program does it and runs the app in its place. An explicit
// SERVER_PORT wins over PORT.
#include <stdio.h>
#include <stdlib.h>
#include <unistd.h>

#define APP "/app/oxabl-cache-app"
#define PORT_MAX 65535L

int main(int argc, char **argv) {
    const char *port = getenv("PORT");
    if (port != NULL && getenv("SERVER_PORT") == NULL) {
        char *end = NULL;
        long value = strtol(port, &end, 10);
        if (*port == '\0' || *end != '\0' || value < 1 || value > PORT_MAX) {
            fprintf(stderr, "launch: PORT must be a number from 1 to %ld\n", PORT_MAX);
            return 2;
        }
        if (setenv("SERVER_PORT", port, 1) != 0) {
            perror("launch: setenv");
            return 2;
        }
    }
    if (argc < 1) {
        return 2;
    }
    argv[0] = (char *)APP;
    execv(APP, argv);
    perror("launch: exec " APP);
    return 127;
}
