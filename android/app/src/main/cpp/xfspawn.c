#include <jni.h>
#include <fcntl.h>
#include <spawn.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
#include <android/log.h>
#include <sys/wait.h>

#define LOG_TAG "xfspawn"

extern char **environ;

static void free_argv(char **argv, int count) {
    if (!argv) return;
    for (int i = 0; i < count; i++) free(argv[i]);
    free(argv);
}

JNIEXPORT jint JNICALL
Java_com_xiaofengxfc_xfaccelerator_NativeProcess_spawn(
        JNIEnv *env, jobject thiz, jstring jbinary, jobjectArray jargs,
        jint tunFd, jstring jlogPath) {
    const char *binary = (*env)->GetStringUTFChars(env, jbinary, NULL);
    const char *logPath = (*env)->GetStringUTFChars(env, jlogPath, NULL);
    if (!binary || !logPath) return -1000;

    int argc = (*env)->GetArrayLength(env, jargs);
    char **argv = (char **) calloc((size_t) argc + 2, sizeof(char *));
    if (!argv) return -1001;
    argv[0] = strdup(binary);
    for (int i = 0; i < argc; i++) {
        jstring item = (jstring) (*env)->GetObjectArrayElement(env, jargs, i);
        const char *text = (*env)->GetStringUTFChars(env, item, NULL);
        argv[i + 1] = strdup(text ? text : "");
        if (text) (*env)->ReleaseStringUTFChars(env, item, text);
        (*env)->DeleteLocalRef(env, item);
    }
    argv[argc + 1] = NULL;

    // Open the log first and keep it away from fd 3. If open() happens to land on
    // fd 3, the child's dup2(tunFd, 3) would overwrite it and the later
    // dup2(logFd, STDOUT) would point stdout at the TUN device, breaking the tunnel.
    int logFd = open(logPath, O_WRONLY | O_CREAT | O_APPEND, 0644);
    if (logFd == 3) {
        int moved = fcntl(logFd, F_DUPFD, 10);
        if (moved >= 0) {
            close(logFd);
            logFd = moved;
        }
    }

    posix_spawn_file_actions_t actions;
    posix_spawn_file_actions_init(&actions);

    // Android opens ParcelFileDescriptor with CLOEXEC; clear it so the child keeps the tun fd.
    if (tunFd > 2) {
        int fdFlags = fcntl(tunFd, F_GETFD);
        if (fdFlags != -1) fcntl(tunFd, F_SETFD, fdFlags & ~FD_CLOEXEC);
    }

    // Normalize the VpnService tun fd to fd 3 so tun2socks can use a fixed value.
    if (tunFd > 2 && tunFd != 3) {
        posix_spawn_file_actions_adddup2(&actions, tunFd, 3);
    }

    if (logFd >= 0) {
        posix_spawn_file_actions_adddup2(&actions, logFd, STDOUT_FILENO);
        posix_spawn_file_actions_adddup2(&actions, logFd, STDERR_FILENO);
        posix_spawn_file_actions_addclose(&actions, logFd);
    }

    pid_t pid = 0;
    int rc = posix_spawn(&pid, binary, &actions, NULL, argv, environ);

    posix_spawn_file_actions_destroy(&actions);
    if (logFd >= 0) close(logFd);
    free_argv(argv, argc + 1);
    (*env)->ReleaseStringUTFChars(env, jbinary, binary);
    (*env)->ReleaseStringUTFChars(env, jlogPath, logPath);

    if (rc != 0) {
        __android_log_print(ANDROID_LOG_ERROR, LOG_TAG, "posix_spawn failed: %d (%s)", rc, strerror(rc));
        return -rc;
    }
    __android_log_print(ANDROID_LOG_INFO, LOG_TAG, "mihomo spawned pid=%d tunFd=%d", (int) pid, (int) tunFd);
    return (jint) pid;
}

JNIEXPORT jint JNICALL
Java_com_xiaofengxfc_xfaccelerator_NativeProcess_reap(JNIEnv *env, jobject thiz, jint pid) {
    int status = 0;
    pid_t result = waitpid((pid_t) pid, &status, WNOHANG);
    return (jint) result;
}
