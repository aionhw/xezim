-- IEEE 1076-2008 10.10. Check both directions and nonzero labels.
library ieee;
use ieee.std_logic_1164.all;
use ieee.numeric_std.all;
entity address_loop is end;
architecture rtl of address_loop is
  signal addr : unsigned(14 downto 0) := (others => '0');
  signal result : integer := -1;
begin
  process(all)
    variable data : bit_vector(2 to 33);
    variable decoded : integer;
  begin
    decoded := -1;
    data := (others => '0');
    for i in 2 to 33 loop
      if addr = 16#100# + (i - 2) * 4 then
        data(i) := '1';
      end if;
    end loop;
    for i in data'reverse_range loop
      if data(i) = '1' then decoded := i; end if;
    end loop;
    result <= decoded;
  end process;
  process begin
    wait for 1 ns;
    assert result = -1 severity failure;
    for i in 31 downto 0 loop
      addr <= to_unsigned(256 + 4 * i, addr'length);
      wait for 1 ns;
      assert result = i + 2 severity failure;
    end loop;
    addr <= to_unsigned(259, addr'length);
    wait for 1 ns;
    assert result = -1 severity failure;
    report "PASS address loop";
    wait;
  end process;
end;
