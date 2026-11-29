package com.xiaofengxfc.xfaccelerator

object NativeProcess {
    init {
        System.loadLibrary("xfspawn")
    }

    external fun spawn(binary: String, args: Array<String>, tunFd: Int, logPath: String): Int

    external fun reap(pid: Int): Int
}
