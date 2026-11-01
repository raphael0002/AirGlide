# JNA binds native functions by reflection; UniFFI's generated bindings go through it.
-keep class com.sun.jna.** { *; }
-keepclassmembers class * extends com.sun.jna.** { public *; }
-keep class app.airmouse.core.** { *; }
# JNA's desktop-only AWT helpers do not exist on Android.
-dontwarn java.awt.**
# ML Kit's code scanner (Google Play services) finds its parts by reflection at runtime. R8 full
# mode removed some, and GmsBarcodeScanning.getClient crashed with a NullPointerException in the
# release build only.
-keep class com.google.mlkit.** { *; }
-keep class com.google.android.gms.internal.mlkit_code_scanner.** { *; }
-keep class * implements com.google.firebase.components.ComponentRegistrar { *; }
