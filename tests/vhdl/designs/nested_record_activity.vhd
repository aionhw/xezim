-- Activity includes equal-value transactions, separately for each part.
library ieee;
use ieee.std_logic_1164.all;
entity nested_record_activity is end;
architecture test of nested_record_activity is
  type item is record
    data : std_logic_vector(1 downto 0);
  end record;
  type items is array (1 to 2) of item;
  type bundle is record
    arr : items;
    other : std_logic;
  end record;
  signal hw : bundle;
begin
  hw.other <= '1';
  hw.arr(2).data <= "10";
  process
  begin
    hw.arr(1).data <= "01";
    wait for 1 ns;
    hw.arr(1).data <= "01";
    wait for 0 ns;
    assert hw.arr(1).data'active and not hw.arr(1).data'event severity failure;
    assert hw.arr(1).data(0)'active and not hw.arr(2).data'active severity failure;
    assert hw.arr(2).data'last_active = 1 ns severity failure;
    assert hw.other'last_active = 1 ns severity failure;
    report "PASS";
    wait;
  end process;
end architecture;
