package reader.app

import android.view.KeyEvent

/** A hardware keyboard's keys, handed by the activity to whatever screen is showing before any view sees them. */
class Keys {
    var handler: ((KeyEvent) -> Boolean)? = null
}
