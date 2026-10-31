# JNA binds native functions by reflection; UniFFI's generated bindings go through it.
-keep class com.sun.jna.** { *; }
-keepclassmembers class * extends com.sun.jna.** { public *; }
-keep class app.airmouse.core.** { *; }
# JNA's desktop-only AWT helpers do not exist on Android.
-dontwarn java.awt.**
